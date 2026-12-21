//! Local web UI for playing a whole team against the engine.
//!
//! usage: ui [port] [threads] [hash-mb]   (default 8080, 4 threads, 64 MB) then open http://localhost:<port>
//!
//! You hold one team (two seats); the engine holds the other. Moves follow the engine's fixed ply
//! order (`SeatOrder`, default SYM: A-White, B-White, A-Black, B-Black; BUGHOUSE_ORDER=sym|mix|skew
//! selects another). You have unlimited
//! time. On the engine's turn it searches without a limit and shows each completed depth; it
//! plays its current best move only when you press "Move now".
//!
//! Only std is used: a tiny blocking HTTP server, one thread per request. The page is ui/index.html.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use bughouse_uci::eval::evaluate;
use bughouse_uci::game::{Game, MATE};
use bughouse_uci::search::{search_with, Control, Options, SearchResult, TranspositionTable};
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
}

struct DepthInfo {
    depth: u32,
    seldepth: u32,
    best: String,
    san: String,
    /// Team 1's point of view.
    score: i32,
    ms: u128,
    nodes: u64,
}

struct Thinking {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<SearchResult>,
    started: Instant,
}

struct State {
    /// Team the human plays (1 = A-White + B-Black, 2 = B-White + A-Black).
    team: u8,
    snaps: Vec<Snapshot>,
    /// Bumped on every position change so a stale search cannot write into the new one.
    generation: u64,
    history: Vec<DepthInfo>,
    thinking: Option<Thinking>,
    tt: Arc<TranspositionTable>,
    threads: usize,
    hash_mb: usize,
    message: String,
}

type Shared = Arc<Mutex<State>>;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(8080);
    let threads: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4).max(1);
    let hash_mb: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(64).max(1);
    let state = Arc::new(Mutex::new(State {
        team: 1,
        snaps: vec![Snapshot { game: Game::start_with(bughouse_uci::game::SeatOrder::from_env()), ply: None }],
        generation: 0,
        history: Vec::new(),
        thinking: None,
        tt: Arc::new(TranspositionTable::new(hash_mb)),
        threads,
        hash_mb,
        message: String::new(),
    }));
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind port");
    println!("bughouse UI: open http://localhost:{port}  (search threads: {threads}, hash: {hash_mb} MB)");
    for stream in listener.incoming().flatten() {
        let state = Arc::clone(&state);
        std::thread::spawn(move || handle(stream, &state));
    }
}

fn handle(mut stream: TcpStream, state: &Shared) {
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
        "/state" => ("application/json", state_json(&state.lock().unwrap())),
        "/new" => {
            let team = if param("team").as_deref() == Some("2") { 2 } else { 1 };
            new_game(state, team);
            ("application/json", state_json(&state.lock().unwrap()))
        }
        "/move" => {
            if let Some(m) = param("uci") {
                user_move(state, &m);
            }
            ("application/json", state_json(&state.lock().unwrap()))
        }
        "/go" => {
            engine_move(state);
            ("application/json", state_json(&state.lock().unwrap()))
        }
        "/undo" => {
            undo(state);
            ("application/json", state_json(&state.lock().unwrap()))
        }
        _ => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn current(st: &State) -> &Game {
    &st.snaps.last().unwrap().game
}

fn engine_to_move(st: &State) -> bool {
    let g = current(st);
    g.result.is_none() && g.team_to_move() != st.team && !g.legal_moves().is_empty()
}

/// Stops a running search and waits for it. Call without holding the lock.
fn stop_search(state: &Shared) -> Option<SearchResult> {
    let thinking = state.lock().unwrap().thinking.take()?;
    thinking.stop.store(true, Ordering::Relaxed);
    thinking.handle.join().ok()
}

/// Called with the lock held, after any position change.
fn position_changed(state: &Shared, st: &mut State) {
    st.generation += 1;
    st.history.clear();
    if engine_to_move(st) {
        start_search(state, st);
    }
}

fn start_search(state: &Shared, st: &mut State) {
    let game = current(st).clone();
    let generation = st.generation;
    let tt = Arc::clone(&st.tt);
    let threads = st.threads;
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = Arc::clone(&stop);
    let shared = Arc::clone(state);
    let started = Instant::now();
    let handle = std::thread::spawn(move || {
        let control = Control { stop: &stop2, deadline: None, eval: &evaluate };
        let (idx, _) = game.seat_to_move();
        search_with(&game, 64, threads, &control, Options::default(), &tt, |r| {
            let Some(best) = r.best else { return };
            let san = SanPlus::from_move(game.boards[idx].clone(), best).to_string();
            let mut st = shared.lock().unwrap();
            if st.generation == generation {
                st.history.push(DepthInfo {
                    depth: r.depth,
                    seldepth: r.seldepth,
                    best: best.to_uci(CastlingMode::Standard).to_string(),
                    san,
                    score: r.score,
                    ms: started.elapsed().as_millis(),
                    nodes: r.nodes,
                });
            }
        })
    });
    st.thinking = Some(Thinking { stop, handle, started });
}

fn push(st: &mut State, m: Move) {
    let g = current(st).clone();
    let (board, color) = g.seat_to_move();
    let san = SanPlus::from_move(g.boards[board].clone(), m).to_string();
    let uci = m.to_uci(CastlingMode::Standard).to_string();
    st.snaps.push(Snapshot { game: g.push(m), ply: Some(Ply { board, color, uci, san }) });
}

fn new_game(state: &Shared, team: u8) {
    stop_search(state);
    let mut st = state.lock().unwrap();
    st.team = team;
    st.snaps = vec![Snapshot { game: Game::start_with(bughouse_uci::game::SeatOrder::from_env()), ply: None }];
    // Free the old table before allocating the new one, so peak memory stays at one table.
    st.tt = Arc::new(TranspositionTable::new(1));
    st.tt = Arc::new(TranspositionTable::new(st.hash_mb));
    st.message.clear();
    position_changed(state, &mut st);
}

fn user_move(state: &Shared, text: &str) {
    let mut st = state.lock().unwrap();
    st.message.clear();
    let g = current(&st).clone();
    if g.result.is_some() || g.team_to_move() != st.team {
        st.message = "Not your turn.".into();
        return;
    }
    let (idx, _) = g.seat_to_move();
    let m = UciMove::from_str(text).ok().and_then(|u| u.to_move(&g.boards[idx]).ok());
    match m {
        Some(m) if g.legal_moves().contains(&m) => {
            push(&mut st, m);
            position_changed(state, &mut st);
        }
        _ => st.message = format!("Illegal move {text}."),
    }
}

fn engine_move(state: &Shared) {
    let result = stop_search(state);
    let mut st = state.lock().unwrap();
    if !engine_to_move(&st) {
        return;
    }
    let g = current(&st).clone();
    let best = result.and_then(|r| r.best).or_else(|| g.legal_moves().first().copied());
    if let Some(m) = best {
        push(&mut st, m);
        st.message.clear();
        position_changed(state, &mut st);
    }
}

/// Takes back to the last position before your most recent move.
fn undo(state: &Shared) {
    stop_search(state);
    let mut st = state.lock().unwrap();
    let team = st.team;
    let cur = st.snaps.len() - 1;
    let target = (0..cur).rev().find(|&i| st.snaps[i].game.team_to_move() == team).unwrap_or(0);
    st.snaps.truncate(target + 1);
    st.message.clear();
    position_changed(state, &mut st);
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

fn state_json(st: &State) -> String {
    let g = current(st);
    let (to_board, to_color) = g.seat_to_move();
    let user_turn = g.result.is_none() && g.team_to_move() == st.team;

    let mut boards = Vec::new();
    for i in 0..2 {
        let fen = Fen::from_position(&g.boards[i], EnPassantMode::Legal).to_string();
        let last = st.snaps.iter().rev().find_map(|s| s.ply.as_ref().filter(|p| p.board == i)).map(|p| p.uci.clone());
        boards.push(format!(
            "{{\"fen\":\"{}\",\"check\":{},\"last\":{}}}",
            esc(&fen),
            g.boards[i].is_check(),
            last.map_or("null".into(), |u| format!("\"{u}\""))
        ));
    }

    let legal: Vec<String> = if user_turn {
        g.legal_moves().iter().map(|m| format!("\"{}\"", m.to_uci(CastlingMode::Standard))).collect()
    } else {
        Vec::new()
    };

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
            format!("{{\"seat\":\"{seat}\",\"san\":\"{}\",\"uci\":\"{}\"}}", esc(&p.san), p.uci)
        })
        .collect();

    let result = match g.result {
        None if g.legal_moves().is_empty() => "\"No legal moves for the side to move.\"".to_string(),
        None => "null".into(),
        Some(0) => "\"Draw (stalemate)\"".into(),
        Some(r) => {
            let winner = if r > 0 { 1 } else { 2 };
            format!("\"{}\"", if winner == st.team { "You win" } else { "Engine wins" })
        }
    };

    let history: Vec<String> = st
        .history
        .iter()
        .map(|d| {
            format!(
                "{{\"depth\":{},\"seldepth\":{},\"best\":\"{}\",\"san\":\"{}\",\"score\":\"{}\",\"cp\":{},\"ms\":{},\"nodes\":{}}}",
                d.depth,
                d.seldepth,
                d.best,
                esc(&d.san),
                score_text(d.score, st.team),
                team_score(d.score, st.team).clamp(-3000, 3000),
                d.ms,
                d.nodes
            )
        })
        .collect();
    let (streak, swing, value, label) = stability(&st.history);
    let elapsed = st.thinking.as_ref().map_or(0, |t| t.started.elapsed().as_millis());

    format!(
        "{{\"team\":{},\"seats\":[{}],\"toMove\":{{\"board\":{},\"color\":\"{}\"}},\"userTurn\":{},\"boards\":[{}],\"legal\":[{}],\"log\":[{}],\"result\":{},\"message\":\"{}\",\
\"engine\":{{\"thinking\":{},\"elapsedMs\":{},\"history\":[{}],\"stability\":{{\"streak\":{},\"swing\":{},\"value\":{},\"label\":\"{}\"}}}}}}",
        st.team,
        g.order
            .seats()
            .iter()
            .map(|&(b, c)| format!("[{b},\"{}\"]", if c == Color::White { "white" } else { "black" }))
            .collect::<Vec<_>>()
            .join(","),
        to_board,
        if to_color == Color::White { "white" } else { "black" },
        user_turn,
        boards.join(","),
        legal.join(","),
        log.join(","),
        result,
        esc(&st.message),
        st.thinking.is_some() && engine_to_move(st),
        elapsed,
        history.join(","),
        streak,
        swing,
        value,
        label
    )
}
