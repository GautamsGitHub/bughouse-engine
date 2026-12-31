//! Local web UI for playing a whole team against the engine.
//!
//! usage: ui [port] [threads] [hash-mb]   (default 8080, 4 threads, 64 MB) then open http://localhost:<port>
//!
//! You hold one team (two seats); the engine holds the other. The game itself is in `session`;
//! BUGHOUSE_ORDER=sym|mix|skew selects the order of the fixed-order format.
//!
//! Requests only change the state. One controller thread runs every engine search: it takes the
//! current position, searches without holding the lock, and plays only if the position is still
//! the same (`generation`).
//!
//! Only std is used: a tiny blocking HTTP server, one thread per request. The page is ui/index.html.
//! `web/build.sh` builds the same page to run without this server.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bughouse_uci::game::{SeatOrder, Timing};
use bughouse_uci::search::TranspositionTable;
use bughouse_uci::session::{state_json, Decision, DepthInfo, Engine, Host, Session, Status, Task};
use shakmaty::Move;

const PAGE: &str = include_str!("../../ui/index.html");
const PIECES_CSS: &str = include_str!("../../ui/pieces.css");

struct Server {
    state: Mutex<Session>,
    /// Signalled on every change of `generation` or `move_now`.
    changed: Condvar,
    tt: TranspositionTable,
    threads: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(8080);
    let threads: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4).max(1);
    let hash_mb: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(64).max(1);
    let server = Arc::new(Server::new(threads, hash_mb));
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind port");
    println!("bughouse UI: open http://localhost:{port}  (search threads: {threads}, hash: {hash_mb} MB)");
    let controller = Arc::clone(&server);
    std::thread::spawn(move || controller.run_engine());
    for stream in listener.incoming().flatten() {
        let server = Arc::clone(&server);
        std::thread::spawn(move || handle(stream, &server));
    }
}

/// The fixed-order format's order: BUGHOUSE_ORDER if it names a fixed order, else the default.
fn fixed_order() -> SeatOrder {
    match Timing::from_env() {
        Timing::Delay => SeatOrder::default(),
        Timing::Ordered(order) => order,
    }
}

fn handle(mut stream: TcpStream, server: &Server) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    // Skip headers; every parameter travels in the query string.
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            _ => {}
        }
    }
    let target = request_line.split_whitespace().nth(1).unwrap_or("/");
    let (ctype, body) = match target {
        "/" => ("text/html; charset=utf-8", PAGE.to_string()),
        "/pieces.css" => ("text/css", PIECES_CSS.to_string()),
        _ => match server.request(target) {
            Some(json) => ("application/json", json),
            None => {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
        },
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

impl Server {
    fn new(threads: usize, hash_mb: usize) -> Server {
        Server {
            state: Mutex::new(Session::new(fixed_order())),
            changed: Condvar::new(),
            tt: TranspositionTable::new(hash_mb),
            threads,
        }
    }

    /// Locks the state, first ending the game if a clock has run out.
    fn lock(&self) -> MutexGuard<'_, Session> {
        let mut st = self.state.lock().unwrap();
        let generation = st.generation;
        st.check_clock();
        if st.generation != generation {
            self.changed.notify_all();
        }
        st
    }

    /// Carries out a request and returns the new state. None if there is no such request.
    fn request(&self, target: &str) -> Option<String> {
        let mut st = self.lock();
        if !st.request(target) {
            return None;
        }
        self.changed.notify_all();
        if st.move_now {
            // Wait briefly so that the reply shows the move.
            let generation = st.generation;
            st = self.changed.wait_timeout_while(st, Duration::from_secs(1), |st| st.generation == generation).unwrap().0;
        }
        Some(state_json(&st))
    }

    fn run_engine(&self) {
        loop {
            let task = self.next_task();
            let host = Running { server: self, task: &task };
            // None: the position changed meanwhile. The next task has the new one.
            let _ = Engine { tt: &self.tt, threads: self.threads, host: &host }.decide(&task).and_then(|d| self.act(&task, d));
        }
    }

    /// Blocks until there is something to search: the engine's turn, or running clocks.
    fn next_task(&self) -> Task {
        let mut st = self.lock();
        loop {
            if std::mem::take(&mut st.new_table) {
                self.tt.clear();
            }
            if let Some(task) = st.task() {
                return task;
            }
            st = self.changed.wait(st).unwrap();
        }
    }

    fn act(&self, task: &Task, decision: Decision) -> Option<()> {
        let moves = match decision {
            Decision::Wait => {
                // Until the position changes, if only because a clock runs out.
                let end = task.clock.as_ref().and_then(|c| c.deadline(0).min(c.deadline(1)));
                return self.wait_until(task, end);
            }
            Decision::Play(moves, None) => moves,
            Decision::Play(moves, at) => {
                self.wait_until(task, at)?;
                moves
            }
            Decision::PlayOnRequest(moves) => {
                self.wait_until(task, None)?;
                moves
            }
        };
        self.current(task)?.play(&moves);
        self.changed.notify_all();
        Some(())
    }

    /// The locked state if `task` is still the current position.
    fn current(&self, task: &Task) -> Option<MutexGuard<'_, Session>> {
        Some(self.lock()).filter(|st| st.generation == task.generation)
    }

    /// Waits for "Move now" or until `end`. None if the position changed.
    fn wait_until(&self, task: &Task, end: Option<Instant>) -> Option<()> {
        let mut st = self.current(task)?;
        while !st.move_now {
            st = match end.map(|e| e.saturating_duration_since(Instant::now())) {
                Some(Duration::ZERO) => break,
                Some(left) => self.changed.wait_timeout(st, left).unwrap().0,
                None => self.changed.wait(st).unwrap(),
            };
            if st.generation != task.generation {
                return None;
            }
        }
        Some(())
    }
}

/// The host of the controller's current task.
struct Running<'a> {
    server: &'a Server,
    task: &'a Task,
}

impl Host for Running<'_> {
    fn begin(&self, status: Status) -> Option<(Arc<AtomicBool>, bool)> {
        let mut st = self.server.current(self.task)?;
        st.begin(status);
        st.stop = Arc::new(AtomicBool::new(false));
        Some((Arc::clone(&st.stop), st.move_now))
    }

    fn report(&self, info: DepthInfo, _ready: &[(usize, Move)]) {
        if let Some(mut st) = self.server.current(self.task) {
            st.history.push(info);
        }
    }

    fn hurry(&self) -> Option<bool> {
        self.server.current(self.task).map(|st| st.move_now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bughouse_uci::game::Game;
    use bughouse_uci::session::{result_text, Format};

    /// White is mated by Qh4, but a piece on f2 or g3 would block.
    const WAITING_MATE: &str = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR[] w KQkq - 1 3";
    const START: &str = bughouse_uci::game::START_FEN;

    /// Runs a game with 2 s per move from a position until it ends (or `plies` are played).
    fn run(human: u8, fen_a: &str, fen_b: &str, plies: usize) -> (Option<String>, Vec<(usize, String)>) {
        run_format(Format::Timed(Duration::from_secs(2)), human, fen_a, fen_b, plies)
    }

    fn run_format(format: Format, human: u8, fen_a: &str, fen_b: &str, plies: usize) -> (Option<String>, Vec<(usize, String)>) {
        let server = Arc::new(Server::new(1, 1));
        server.lock().new_game(human, format);
        server.lock().think = Some(Duration::from_millis(200));
        server.lock().snaps[0].game = Game::from_fens_timed(fen_a, fen_b, Timing::Delay).unwrap();
        let controller = Arc::clone(&server);
        std::thread::spawn(move || controller.run_engine());
        server.lock().set_running(true);
        server.changed.notify_all();
        loop {
            std::thread::sleep(Duration::from_millis(20));
            let st = server.lock();
            if st.over() || st.snaps.len() > plies {
                let moves = st.snaps.iter().filter_map(|s| s.ply.as_ref()).map(|p| (p.board, p.uci.clone())).collect();
                return (result_text(&st), moves);
            }
        }
    }

    #[test]
    fn a_mated_player_waits_until_its_clock_runs_out() {
        let (result, moves) = run(2, WAITING_MATE, START, 9);
        assert!(moves.is_empty());
        assert_eq!(result.as_deref(), Some("You win: checkmate, no blocking piece in time"));
    }

    #[test]
    fn the_partner_feeds_a_blocking_piece() {
        // The engine holds A-Black and the mated B-White; dxe4 wins the pawn that can block.
        let fen_a = "rnbqkbnr/ppp1pppp/8/3p4/4P3/P7/1PPP1PPP/RNBQKBNR[] b KQkq - 0 2";
        let (_, moves) = run(1, fen_a, WAITING_MATE, 2);
        assert_eq!(moves[0], (0, "d5e4".into()));
        assert!(moves[1].0 == 1 && moves[1].1.starts_with("P@"), "{moves:?}");
    }

    #[test]
    fn alternating_engine_plays_its_whole_turn() {
        // The engine's turn as team 2: a move on each board, and then it waits.
        let fen_a = "rnbqkbnr/pppppppp/8/8/8/P7/1PPPPPPP/RNBQKBNR[] b KQkq - 0 1";
        let (result, moves) = run_format(Format::Alternating, 1, fen_a, START, 2);
        assert_eq!((result, moves[0].0 + moves[1].0), (None, 1));
        // The mated B-White needs the pawn from board A first.
        let fen_a = "rnbqkbnr/ppp1pppp/8/3p4/4P3/P7/1PPP1PPP/RNBQKBNR[] b KQkq - 0 2";
        let (_, moves) = run_format(Format::Alternating, 1, fen_a, WAITING_MATE, 2);
        assert_eq!(moves[0], (0, "d5e4".into()));
        assert!(moves[1].0 == 1 && moves[1].1.starts_with("P@"), "{moves:?}");
    }

    #[test]
    fn the_partner_of_a_stuck_player_still_moves() {
        let fen_a = "rnbqkbnr/pppppppp/8/8/8/P7/1PPPPPPP/RNBQKBNR[] b KQkq - 0 1";
        let (_, moves) = run(1, fen_a, WAITING_MATE, 1);
        assert_eq!((moves.len(), moves[0].0), (1, 0));
    }
}
