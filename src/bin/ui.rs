//! Local web UI for playing a whole team against the engine.
//!
//! usage: ui [port] [threads] [hash-mb]   (default 8080, 4 threads, 64 MB) then open http://localhost:<port>
//!
//! You hold one team (two seats); the engine holds the other. There are two formats:
//! - Fixed order: moves follow the engine's ply order (default SYM: A-White, B-White, A-Black,
//!   B-Black; BUGHOUSE_ORDER=sym|mix|skew selects another) without clocks. The engine thinks until
//!   you press "Move now".
//! - Delay: every player has N seconds per move, on both boards at once (see `clock`). You may move
//!   on either board whenever your seat there is on move, and the engine does the same.
//!
//! Requests only change the state. One controller thread runs every engine search: it takes the
//! current position, searches without holding the lock, and plays only if the position is still
//! the same (`generation`).
//!
//! Only std is used: a tiny blocking HTTP server, one thread per request. The page is ui/index.html.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bughouse_uci::clock::{margin, min_search, share_end, should_hold, Clock};
use bughouse_uci::eval::evaluate;
use bughouse_uci::game::{team_of, Game, SeatOrder, Timing, MATE};
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Color, EnPassantMode, Move, Position};

const PAGE: &str = include_str!("../../ui/index.html");
const PIECES_CSS: &str = include_str!("../../ui/pieces.css");

/// One position in the game. `ply` is the move that led here (None for the start).
struct Snapshot {
    game: Game,
    ply: Option<Ply>,
}

struct Ply {
    board: usize,
    color: Color,
    uci: String,
    san: String,
    /// Time left on the mover's clock (Delay only).
    left: Option<Duration>,
}

struct DepthInfo {
    depth: u32,
    seldepth: u32,
    /// Board, UCI and SAN of the best move. None when it would be a hint for the human.
    best: Option<(usize, String, String)>,
    /// Team 1's point of view.
    score: i32,
    ms: u128,
    nodes: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Idle,
    Thinking,
    /// Has a move ready but prefers the human to move first.
    Holding,
    /// Its only seat on move has no legal move and waits for a piece.
    Stuck,
    /// Searching on the human's time.
    Pondering,
}

struct State {
    /// Team the human plays (1 = A-White + B-Black, 2 = B-White + A-Black).
    team: u8,
    snaps: Vec<Snapshot>,
    /// Set in the Delay format only.
    clock: Option<Clock>,
    /// The board whose player ran out of time.
    flagged: Option<usize>,
    /// Bumped on every change of position or clock, so a stale search cannot act on the new one.
    generation: u64,
    /// The human asked for a move at once.
    move_now: bool,
    /// Stops the running search, if any.
    stop: Arc<AtomicBool>,
    status: Status,
    /// When the current search began.
    since: Instant,
    history: Vec<DepthInfo>,
    /// Clear the hash table before the next search.
    new_table: bool,
    message: String,
}

struct Server {
    state: Mutex<State>,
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

/// The untimed format's order: BUGHOUSE_ORDER if it names a fixed order, else the default.
fn fixed_order() -> Timing {
    match Timing::from_env() {
        Timing::Delay => Timing::Ordered(SeatOrder::default()),
        ordered => ordered,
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
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let param = |name: &str| {
        query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == name).then(|| v.replace("%40", "@"))
        })
    };

    let (ctype, body) = match path {
        "/" => ("text/html; charset=utf-8", PAGE.to_string()),
        "/pieces.css" => ("text/css", PIECES_CSS.to_string()),
        _ => {
            match path {
                "/state" => {}
                "/new" => {
                    let team = if param("team").as_deref() == Some("2") { 2 } else { 1 };
                    let delay = param("delay").and_then(|s| s.parse().ok()).map(|n: u64| n.clamp(1, 600));
                    server.new_game(team, delay.map(Duration::from_secs));
                }
                "/move" => {
                    if let Some(m) = param("uci") {
                        server.user_move(&m, param("board").and_then(|b| b.parse().ok()));
                    }
                }
                "/go" => server.move_now(),
                "/undo" => server.undo(),
                "/start" => server.set_running(true),
                "/pause" => server.set_running(false),
                _ => {
                    let _ = stream
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                }
            }
            ("application/json", state_json(&server.lock()))
        }
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

impl State {
    fn game(&self) -> &Game {
        &self.snaps.last().unwrap().game
    }

    fn over(&self) -> bool {
        self.game().result.is_some() || self.flagged.is_some()
    }

    /// Whether `team` is on move on `board` and may play there now.
    fn may_move(&self, team: u8, board: usize) -> bool {
        let g = self.game();
        !self.over()
            && match &self.clock {
                Some(clock) => clock.running() && g.pending(board).1 == team && !g.is_stuck(board),
                None => g.seat_to_move().0 == board && g.team_to_move() == team && !g.legal_moves().is_empty(),
            }
    }

    fn engine_may_move(&self) -> bool {
        (0..2).any(|b| self.may_move(3 - self.team, b))
    }

    /// Call after any change of position or clock: stops the search and restarts the controller.
    fn bump(&mut self, changed: &Condvar) {
        self.generation += 1;
        self.move_now = false;
        self.stop.store(true, Ordering::Relaxed);
        self.history.clear();
        self.since = Instant::now();
        self.status = if self.engine_may_move() { Status::Thinking } else { Status::Idle };
        changed.notify_all();
    }

    /// Plays a legal move on `board`.
    fn add_move(&mut self, board: usize, m: Move) {
        let g = self.game();
        let color = g.boards[board].turn();
        let next = g.play_real(board, m).expect("the move was legal");
        let mut san = SanPlus::from_move(g.boards[board].clone(), m).to_string();
        if self.clock.is_some() && next.result.is_none() {
            // The player may still be given a piece to block with.
            san = san.replace('#', "+");
        }
        let uci = m.to_uci(CastlingMode::Standard).to_string();
        let now = Instant::now();
        let left = self.clock.as_ref().map(|c| c.left(board, now));
        if let Some(clock) = &mut self.clock {
            clock.restart(board, now);
        }
        self.snaps.push(Snapshot { game: next, ply: Some(Ply { board, color, uci, san, left }) });
    }
}

// ---------------------------------------------------------------------------------------------
// Requests

impl Server {
    /// Starts with an untimed game, the human playing team 1.
    fn new(threads: usize, hash_mb: usize) -> Server {
        Server {
            state: Mutex::new(State {
                team: 1,
                snaps: vec![Snapshot { game: Game::start_timed(fixed_order()), ply: None }],
                clock: None,
                flagged: None,
                generation: 0,
                move_now: false,
                stop: Arc::new(AtomicBool::new(false)),
                status: Status::Idle,
                since: Instant::now(),
                history: Vec::new(),
                new_table: false,
                message: String::new(),
            }),
            changed: Condvar::new(),
            tt: TranspositionTable::new(hash_mb),
            threads,
        }
    }

    /// Locks the state, first ending the game if a clock has run out. Every access goes through
    /// here, so nothing can be played after a deadline.
    fn lock(&self) -> MutexGuard<'_, State> {
        let mut st = self.state.lock().unwrap();
        self.check_clock(&mut st);
        st
    }

    fn check_clock(&self, st: &mut State) {
        if st.over() {
            return;
        }
        if let Some(board) = st.clock.as_ref().and_then(|c| c.expired(Instant::now())) {
            st.flagged = Some(board);
            st.bump(&self.changed);
        }
    }

    fn new_game(&self, team: u8, per_move: Option<Duration>) {
        let mut st = self.lock();
        st.team = team;
        let timing = if per_move.is_some() { Timing::Delay } else { fixed_order() };
        st.snaps = vec![Snapshot { game: Game::start_timed(timing), ply: None }];
        st.clock = per_move.map(Clock::new);
        st.flagged = None;
        st.new_table = true;
        st.message.clear();
        st.bump(&self.changed);
    }

    /// Starts, resumes or pauses the clocks.
    fn set_running(&self, run: bool) {
        let mut st = self.lock();
        if st.over() {
            return;
        }
        let Some(clock) = &mut st.clock else { return };
        if clock.running() == run {
            return;
        }
        if run { clock.start(Instant::now()) } else { clock.pause(Instant::now()) }
        st.message.clear();
        st.bump(&self.changed);
    }

    /// `board` may be left out in the fixed order, where only one board is on move.
    fn user_move(&self, text: &str, board: Option<usize>) {
        let mut st = self.lock();
        st.message.clear();
        let board = board.filter(|&b| b < 2).unwrap_or(st.game().seat_to_move().0);
        if !st.may_move(st.team, board) {
            st.message = "Not your turn.".into();
            return;
        }
        let position = &st.game().boards[board];
        let m = UciMove::from_str(text).ok().and_then(|u| u.to_move(position).ok());
        match m {
            Some(m) if position.legal_moves().contains(&m) => {
                st.add_move(board, m);
                st.bump(&self.changed);
            }
            _ => st.message = format!("Illegal move {text}."),
        }
    }

    /// "Move now": the controller plays what it has. Waits briefly so the reply shows the move.
    fn move_now(&self) {
        let mut st = self.lock();
        if !st.engine_may_move() {
            return;
        }
        st.message.clear();
        st.move_now = true;
        st.stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
        let generation = st.generation;
        let _ = self.changed.wait_timeout_while(st, Duration::from_secs(1), |st| st.generation == generation);
    }

    /// Takes back to the last position before your most recent move. Not in the Delay format.
    fn undo(&self) {
        let mut st = self.lock();
        if st.clock.is_some() {
            return;
        }
        let team = st.team;
        let cur = st.snaps.len() - 1;
        let target = (0..cur).rev().find(|&i| st.snaps[i].game.team_to_move() == team).unwrap_or(0);
        st.snaps.truncate(target + 1);
        st.message.clear();
        st.bump(&self.changed);
    }
}

// ---------------------------------------------------------------------------------------------
// Engine controller

/// The position the controller is working on.
struct Task {
    game: Game,
    generation: u64,
    /// The engine's team.
    team: u8,
    clock: Option<Clock>,
}

/// Outcome of one search.
struct Found {
    best: Option<(usize, Move)>,
    /// Score at each completed depth, team 1's point of view.
    scores: Vec<i32>,
}

impl Task {
    fn min_search(&self) -> Duration {
        self.clock.as_ref().map_or(Duration::from_millis(100), |c| min_search(c.per_move))
    }

    fn deadline(&self, board: usize) -> Instant {
        self.clock.as_ref().and_then(|c| c.deadline(board)).expect("the clocks are running")
    }

    /// When the engine must have moved on `board`.
    fn play_by(&self, board: usize) -> Instant {
        self.deadline(board) - margin(self.clock.as_ref().unwrap().per_move)
    }
}

impl Server {
    fn run_engine(&self) {
        loop {
            let task = self.next_task();
            // None: the position changed meanwhile. The next task has the new one.
            let _ = if task.clock.is_none() {
                self.fixed_order_move(&task)
            } else {
                let mine: Vec<usize> = (0..2).filter(|&b| task.game.pending(b).1 == task.team).collect();
                match mine[..] {
                    [] => self.wait_for_human(&task, Status::Pondering),
                    [board] => self.move_or_hold(&task, board),
                    _ => self.play_pair(&task),
                }
            };
        }
    }

    /// Blocks until there is something to search: the engine's turn, or running clocks.
    fn next_task(&self) -> Task {
        let mut st = self.lock();
        loop {
            if std::mem::take(&mut st.new_table) {
                self.tt.clear();
            }
            let live = st.clock.as_ref().map_or(st.engine_may_move(), |c| c.running() && !st.over());
            if live {
                let game = st.game().clone();
                return Task { game, generation: st.generation, team: 3 - st.team, clock: st.clock.clone() };
            }
            st = self.changed.wait(st).unwrap();
        }
    }

    /// Untimed: think until "Move now".
    fn fixed_order_move(&self, task: &Task) -> Option<()> {
        let found = self.think(task, &task.game, None, Status::Thinking)?;
        self.wait_until(task, None)?;
        let board = task.game.seat_to_move().0;
        let best = found.best.or_else(|| Some((board, *task.game.legal_moves().first()?)))?;
        self.play(task, &[best])
    }

    /// The engine cannot move: search the human's turn to warm the hash table.
    fn wait_for_human(&self, task: &Task, status: Status) -> Option<()> {
        let human_turn = task.game.with_team_on_turn(3 - task.team);
        self.think(task, human_turn.as_ref().unwrap_or(&task.game), None, status)?;
        self.wait_until(task, Some(task.deadline(0).min(task.deadline(1))))
    }

    /// The engine is on move on both boards, so no opponent can move and thinking costs nothing.
    /// Finds both moves first, then plays them back to back.
    fn play_pair(&self, task: &Task) -> Option<()> {
        let g = &task.game;
        let stuck = [g.is_stuck(0), g.is_stuck(1)];
        if stuck == [true, true] {
            return self.wait_for_human(task, Status::Stuck);
        }
        let play_by = task.play_by(0).min(task.play_by(1));
        // A stuck partner needs its time to receive a piece, so move sooner then.
        let percent = if stuck[0] || stuck[1] { 25 } else { 80 };
        let end = share_end(Instant::now(), play_by, percent, task.min_search());
        let first = self.think(task, g, Some(end), Status::Thinking)?.best;
        let first = first.or_else(|| self.try_each_move(task, usize::from(stuck[0]), end))?;

        let mut moves = vec![first];
        let next = g.play_on(first.0, first.1)?;
        let other = 1 - first.0;
        if next.result.is_none() && !next.is_stuck(other) {
            let end = share_end(Instant::now(), play_by, 100, task.min_search());
            let second = self.think(task, &next, Some(end), Status::Thinking)?.best;
            moves.push(second.or_else(|| Some((other, *next.boards[other].legal_moves().first()?)))?);
        }
        self.play(task, &moves)
    }

    /// Picks a move on `board` by a short search after each one. For positions where the search has
    /// no move to offer: it counts a stuck partner as lost, but the clocks have not run out yet.
    fn try_each_move(&self, task: &Task, board: usize, end: Instant) -> Option<(usize, Move)> {
        let moves = task.game.boards[board].legal_moves();
        let share = end.saturating_duration_since(Instant::now()) / moves.len().max(1) as u32;
        let stop = AtomicBool::new(false);
        let score = |m: Move| {
            let Some(next) = task.game.play_on(board, m) else { return -MATE };
            let score = next.result.unwrap_or_else(|| {
                let control = Control { stop: &stop, deadline: Some(Instant::now() + share), eval: &evaluate };
                let reply = next.with_team_on_turn(3 - task.team).unwrap_or(next);
                let r = search_with(&reply, 3, 1, &control, Options::default(), &self.tt, |_| {});
                if r.best.is_some() { r.score } else { evaluate(&reply) }
            });
            team_score(score, task.team)
        };
        moves.iter().copied().max_by_key(|&m| score(m)).map(|m| (board, m))
    }

    /// Each team is on move on one board. Compares moving now with letting the human move first.
    fn move_or_hold(&self, task: &Task, board: usize) -> Option<()> {
        let g = &task.game;
        if g.is_stuck(board) {
            return self.wait_for_human(task, Status::Stuck);
        }
        let play_by = task.play_by(board);
        let engine_turn = g.with_team_on_turn(task.team)?;
        let end = share_end(Instant::now(), play_by, 30, task.min_search());
        let now = self.think(task, &engine_turn, Some(end), Status::Thinking)?;
        let mut best = now.best;

        if Instant::now() < play_by && !self.lock().move_now {
            let human_board = 1 - board;
            let wait_scores = if g.is_stuck(human_board) {
                // The human can only wait for a piece, and loses (or draws) if none comes in time.
                let win = if task.team == 1 { MATE } else { -MATE };
                vec![if g.boards[human_board].is_check() { win } else { 0 }]
            } else {
                let human_turn = g.with_team_on_turn(3 - task.team)?;
                let end = share_end(Instant::now(), play_by, 45, task.min_search());
                self.think(task, &human_turn, Some(end), Status::Thinking)?.scores
            };
            if should_hold(&now.scores, &wait_scores, task.team) {
                // Keep improving the move that will be played if the human does not move.
                best = self.think(task, &engine_turn, Some(play_by), Status::Holding)?.best.or(best);
                self.wait_until(task, Some(play_by))?;
            }
        }
        self.play(task, &[best.or_else(|| Some((board, *g.boards[board].legal_moves().first()?)))?])
    }

    /// Searches `game` until `end` or a deadline, or until stopped. None if the task is out of date.
    fn think(&self, task: &Task, game: &Game, end: Option<Instant>, status: Status) -> Option<Found> {
        let started = Instant::now();
        let stop = Arc::new(AtomicBool::new(false));
        let mut deadline = end;
        {
            let mut st = self.current(task)?;
            st.stop = Arc::clone(&stop);
            st.status = status;
            st.since = started;
            st.history.clear();
            // Never search past the end of the game, nor for long once told to move.
            let clocks = (0..2).filter_map(|b| task.clock.as_ref()?.deadline(b));
            let hurry = st.move_now.then(|| started + task.min_search());
            deadline = deadline.into_iter().chain(clocks).chain(hurry).min();
        }
        let engine_turn = game.team_to_move() == task.team;
        let control = Control { stop: &stop, deadline, eval: &evaluate };
        let mut scores = Vec::new();
        let result = search_with(game, 64, self.threads, &control, Options::default(), &self.tt, |r| {
            let Some(m) = r.best else { return };
            scores.push(r.score);
            let best = engine_turn.then(|| {
                let san = SanPlus::from_move(game.boards[r.best_board].clone(), m).to_string();
                (r.best_board, m.to_uci(CastlingMode::Standard).to_string(), san)
            });
            if let Some(mut st) = self.current(task) {
                st.history.push(DepthInfo {
                    depth: r.depth,
                    seldepth: r.seldepth,
                    best,
                    score: r.score,
                    ms: started.elapsed().as_millis(),
                    nodes: r.nodes,
                });
            }
        });
        drop(self.current(task)?);
        Some(Found { best: result.best.map(|m| (result.best_board, m)), scores })
    }

    /// The locked state if `task` is still the current position.
    fn current(&self, task: &Task) -> Option<MutexGuard<'_, State>> {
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

    fn play(&self, task: &Task, moves: &[(usize, Move)]) -> Option<()> {
        let mut st = self.current(task)?;
        for &(board, m) in moves {
            st.add_move(board, m);
        }
        st.message.clear();
        st.bump(&self.changed);
        Some(())
    }
}

// ---------------------------------------------------------------------------------------------
// JSON

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn team_score(score: i32, team: u8) -> i32 {
    if team == 1 { score } else { -score }
}

/// Score text from `team`'s point of view: "+1.25" or "#3" / "#-3" (mate in moves of that board pair).
fn score_text(score: i32, team: u8) -> String {
    let s = team_score(score, team);
    if s.abs() >= MATE - 200 {
        let plies = MATE - s.abs();
        format!("#{}{}", if s < 0 { "-" } else { "" }, (plies + 1) / 2)
    } else {
        format!("{:+.2}", s as f64 / 100.0)
    }
}

/// Stability of the engine's choice over completed depths:
/// streak = trailing depths with the same best move; swing = score range over the last 3 depths.
fn stability(h: &[DepthInfo]) -> (u32, i32, u32, &'static str) {
    let Some(last) = h.last() else { return (0, 0, 0, "waiting") };
    let streak = h.iter().rev().take_while(|d| d.best == last.best).count() as u32;
    let recent: Vec<i32> = h.iter().rev().take(3).map(|d| d.score.clamp(-2000, 2000)).collect();
    let swing = recent.iter().max().unwrap() - recent.iter().min().unwrap();
    let mate = last.score.abs() >= MATE - 200;
    let streak_part = (streak.min(5) as f64) / 5.0;
    let swing_part = 1.0 - (swing.min(200) as f64) / 200.0;
    let mut value = ((0.6 * streak_part + 0.4 * swing_part) * 100.0).round() as u32;
    if h.len() < 3 {
        value = value.min(40);
    }
    if mate && streak >= 2 {
        value = value.max(90);
    }
    let label = match value {
        75.. => "stable",
        45..=74 => "settling",
        _ => "unstable",
    };
    (streak, swing, value, label)
}

fn color_name(color: Color) -> &'static str {
    if color == Color::White { "white" } else { "black" }
}

fn result_text(st: &State) -> Option<String> {
    let g = st.game();
    let wins = |team: u8| if team == st.team { "You win" } else { "Engine wins" };
    if let Some(board) = st.flagged {
        let winner = 3 - g.pending(board).1;
        return Some(match (g.is_stuck(board), g.boards[board].is_check()) {
            (true, true) => format!("{}: checkmate, no blocking piece in time", wins(winner)),
            (true, false) => "Draw (stalemate)".into(),
            _ => format!("{} on time", wins(winner)),
        });
    }
    match g.result {
        None if st.clock.is_none() && g.legal_moves().is_empty() => {
            Some("No legal moves for the side to move.".into())
        }
        None => None,
        Some(0) => Some("Draw (stalemate)".into()),
        Some(r) => Some(wins(if r > 0 { 1 } else { 2 }).into()),
    }
}

fn state_json(st: &State) -> String {
    let g = st.game();
    let now = Instant::now();
    let mut boards = Vec::new();
    for i in 0..2 {
        let fen = Fen::from_position(&g.boards[i], EnPassantMode::Legal).to_string();
        let last = st.snaps.iter().rev().find_map(|s| s.ply.as_ref().filter(|p| p.board == i)).map(|p| p.uci.clone());
        let legal: Vec<String> = if st.may_move(st.team, i) {
            g.boards[i].legal_moves().iter().map(|m| format!("\"{}\"", m.to_uci(CastlingMode::Standard))).collect()
        } else {
            Vec::new()
        };
        // Whether someone is on move here: both boards under Delay, one in a fixed order.
        let on_move = !st.over() && (st.clock.is_some() || g.seat_to_move().0 == i);
        boards.push(format!(
            "{{\"fen\":\"{}\",\"check\":{},\"last\":{},\"color\":\"{}\",\"onMove\":{},\"stuck\":{},\"left\":{},\"legal\":[{}]}}",
            esc(&fen),
            g.boards[i].is_check(),
            last.map_or("null".into(), |u| format!("\"{u}\"")),
            color_name(g.boards[i].turn()),
            on_move,
            st.clock.is_some() && on_move && g.is_stuck(i),
            st.clock.as_ref().map_or("null".into(), |c| c.left(i, now).as_millis().to_string()),
            legal.join(",")
        ));
    }

    let log: Vec<String> = st
        .snaps
        .iter()
        .filter_map(|s| s.ply.as_ref())
        .map(|p| {
            let seat = match (p.board, p.color) {
                (0, Color::White) => "A",
                (1, Color::White) => "B",
                (1, Color::Black) => "b",
                _ => "a",
            };
            format!(
                "{{\"seat\":\"{seat}\",\"you\":{},\"san\":\"{}\",\"uci\":\"{}\",\"left\":{}}}",
                team_of(p.board, p.color) == st.team,
                esc(&p.san),
                p.uci,
                p.left.map_or("null".into(), |d| d.as_millis().to_string())
            )
        })
        .collect();

    let history: Vec<String> = st
        .history
        .iter()
        .map(|d| {
            let (board, uci, san) = match &d.best {
                Some((b, uci, san)) => (b.to_string(), uci.as_str(), san.as_str()),
                None => ("null".into(), "", ""),
            };
            format!(
                "{{\"depth\":{},\"seldepth\":{},\"board\":{board},\"best\":\"{uci}\",\"san\":\"{}\",\"score\":\"{}\",\"ms\":{},\"nodes\":{}}}",
                d.depth,
                d.seldepth,
                esc(san),
                score_text(d.score, st.team),
                d.ms,
                d.nodes
            )
        })
        .collect();
    let (streak, swing, value, label) = stability(&st.history);
    let status = match st.status {
        _ if st.over() => "idle",
        Status::Idle => "idle",
        Status::Thinking => "thinking",
        Status::Holding => "holding",
        Status::Stuck => "stuck",
        Status::Pondering => "pondering",
    };
    let delay = st.clock.as_ref().map_or("null".into(), |c| {
        format!(
            "{{\"seconds\":{},\"running\":{},\"started\":{}}}",
            c.per_move.as_secs(),
            c.running(),
            c.running() || st.snaps.len() > 1 || c.left(0, now) < c.per_move
        )
    });

    format!(
        "{{\"team\":{},\"seats\":[{}],\"delay\":{delay},\"boards\":[{}],\"log\":[{}],\"result\":{},\"message\":\"{}\",\
\"engine\":{{\"status\":\"{status}\",\"canMove\":{},\"elapsedMs\":{},\"history\":[{}],\"stability\":{{\"streak\":{},\"swing\":{},\"value\":{},\"label\":\"{}\"}}}}}}",
        st.team,
        g.order.seats()
            .iter()
            .map(|&(b, c)| format!("[{b},\"{}\"]", color_name(c)))
            .collect::<Vec<_>>()
            .join(","),
        boards.join(","),
        log.join(","),
        result_text(st).map_or("null".into(), |r| format!("\"{}\"", esc(&r))),
        esc(&st.message),
        st.engine_may_move(),
        st.since.elapsed().as_millis(),
        history.join(","),
        streak,
        swing,
        value,
        label
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White is mated by Qh4, but a piece on f2 or g3 would block.
    const WAITING_MATE: &str = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR[] w KQkq - 1 3";
    const START: &str = bughouse_uci::game::START_FEN;

    /// Runs a 2 s Delay game from a position until it ends (or `plies` are played).
    fn run(human: u8, fen_a: &str, fen_b: &str, plies: usize) -> (Option<String>, Vec<(usize, String)>) {
        let server = Arc::new(Server::new(1, 1));
        server.new_game(human, Some(Duration::from_secs(2)));
        server.lock().snaps[0].game = Game::from_fens_timed(fen_a, fen_b, Timing::Delay).unwrap();
        let controller = Arc::clone(&server);
        std::thread::spawn(move || controller.run_engine());
        server.set_running(true);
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
    fn the_partner_of_a_stuck_player_still_moves() {
        let fen_a = "rnbqkbnr/pppppppp/8/8/8/P7/1PPPPPPP/RNBQKBNR[] b KQkq - 0 1";
        let (_, moves) = run(1, fen_a, WAITING_MATE, 1);
        assert_eq!((moves.len(), moves[0].0), (1, 0));
    }
}
