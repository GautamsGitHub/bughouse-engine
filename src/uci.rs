//! UCI front end. Commands: uci, isready, ucinewgame, setoption (Threads, Hash, SearchOptions), position, go, stop,
//! quit, d.
//!
//! position accepts:
//!   position startpos [moves m1 m2 ...]              (plain, fixed ply order; option SeatOrder)
//!   position fen <fenA> | <fenB> [moves m1 m2 ...]  (plain)
//!   position fen <fenA> | <fenB> moves <A moves> | <B moves>   (pychess per-board form)
//!
//! Per-board form is replayed in the fixed order, so the interleaving is exact.

use std::io::{self, BufRead, Write};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use shakmaty::{fen::Fen, uci::UciMove, CastlingMode, EnPassantMode, Move};

use crate::game::{Game, SeatOrder, MATE, START_FEN};
use crate::eval::evaluate;
use crate::search::{search_with, Control, Options, TranspositionTable, DEFAULT_HASH_MB};

pub const ENGINE_NAME: &str = "bughouse-uci 0.2";
pub const ENGINE_AUTHOR: &str = "bughouse-uci contributors";
pub const DEFAULT_DEPTH: u32 = 3;

pub struct Engine {
    game: Game,
    /// Fixed ply order for new games and positions (the SeatOrder option).
    order: SeatOrder,
    threads: usize,
    hash_mb: usize,
    /// Search features, from the SearchOptions string option (see `Options::parse`).
    opts: Options,
    /// Kept across `go` commands of one game; cleared on ucinewgame.
    tt: Arc<TranspositionTable>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

fn move_text(m: &Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            game: Game::start(),
            order: SeatOrder::default(),
            threads: 1,
            hash_mb: DEFAULT_HASH_MB,
            opts: Options::default(),
            tt: Arc::new(TranspositionTable::new(DEFAULT_HASH_MB)),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }

    fn stop_worker(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.stop = Arc::new(AtomicBool::new(false));
    }

    /// Returns false when the engine should quit.
    pub fn handle(&mut self, line: &str, out: &mut dyn Write) -> bool {
        let line = line.trim();
        if line.is_empty() {
            return true;
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        match cmd {
            "uci" => {
                let _ = writeln!(out, "id name {ENGINE_NAME}\nid author {ENGINE_AUTHOR}");
                let _ = writeln!(
                    out,
                    "option name Threads type spin default 1 min 1 max 64\n\
                     option name Hash type spin default {DEFAULT_HASH_MB} min 1 max 4096\n\
                     option name SearchOptions type string default default\n\
                     option name SeatOrder type combo default {} var skew var sym var mix\nuciok",
                    SeatOrder::default().name()
                );
            }
            "isready" => {
                let _ = writeln!(out, "readyok");
            }
            "ucinewgame" => {
                self.stop_worker();
                self.game = Game::start_with(self.order);
                self.tt.clear();
            }
            "setoption" => {
                self.stop_worker();
                self.set_option(rest, out);
            }
            "position" => {
                self.stop_worker();
                self.cmd_position(rest, out);
            }
            "go" => {
                self.stop_worker();
                self.cmd_go(rest, out);
            }
            "stop" => self.stop.store(true, Ordering::Relaxed),
            "quit" => {
                self.stop_worker();
                return false;
            }
            "d" => {
                let [a, b] = &self.game.boards;
                let fa = Fen::from_position(a, EnPassantMode::Legal);
                let fb = Fen::from_position(b, EnPassantMode::Legal);
                let _ = writeln!(out, "info string {fa} | {fb}");
                let _ = writeln!(out, "info string to move {:?}", self.game.seat_to_move());
            }
            other => {
                let _ = writeln!(out, "info string unknown command: {other}");
            }
        }
        true
    }

    fn set_option(&mut self, rest: &str, out: &mut dyn Write) {
        // "name Threads value N"
        let lower = rest.to_ascii_lowercase();
        if let (Some(_), Some(v)) = (lower.strip_prefix("name threads"), lower.split("value ").nth(1)) {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.threads = n.clamp(1, 64);
                return;
            }
        }
        if let (Some(_), Some(v)) = (lower.strip_prefix("name hash"), lower.split("value ").nth(1)) {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.hash_mb = n.clamp(1, 4096);
                self.tt = Arc::new(TranspositionTable::new(self.hash_mb));
                return;
            }
        }
        if lower.starts_with("name seatorder") {
            let v = lower.split_once("value").map_or("", |(_, v)| v.trim());
            match SeatOrder::parse(v) {
                Ok(o) => {
                    self.order = o;
                    self.game = Game::start_with(o);
                    self.tt.clear();
                }
                Err(e) => {
                    let _ = writeln!(out, "info string {e}");
                }
            }
            return;
        }
        if lower.starts_with("name searchoptions") {
            let v = lower.split_once("value").map_or("", |(_, v)| v.trim());
            match Options::parse(v) {
                Ok(o) => self.opts = o,
                Err(e) => {
                    let _ = writeln!(out, "info string {e}");
                }
            }
            return;
        }
        let _ = writeln!(out, "info string unsupported option: {rest}");
    }

    fn cmd_position(&mut self, args: &str, out: &mut dyn Write) {
        // Each branch returns (fen pair, move text with the leading "moves" keyword removed).
        let (fens, moves_part) = if let Some(rest) = args.strip_prefix("startpos") {
            let rest = rest.trim();
            let moves = rest.strip_prefix("moves").unwrap_or("").trim().to_string();
            (format!("{START_FEN} | {START_FEN}"), moves)
        } else if let Some(rest) = args.strip_prefix("fen ") {
            match rest.split_once(" moves") {
                Some((fens, moves)) => (fens.to_string(), moves.trim().to_string()),
                None => (rest.to_string(), String::new()),
            }
        } else {
            let _ = writeln!(out, "info string position needs startpos or fen");
            return;
        };

        let parts: Vec<&str> = fens.split('|').map(str::trim).collect();
        if parts.len() != 2 {
            let _ = writeln!(out, "info string position needs two FENs separated by |");
            return;
        }
        let game = match Game::from_fens_with(parts[0], parts[1], self.order) {
            Ok(g) => g,
            Err(e) => {
                let _ = writeln!(out, "info string {e}");
                return;
            }
        };
        match apply_moves(game, &moves_part) {
            Ok(g) => self.game = g,
            Err(e) => {
                let _ = writeln!(out, "info string {e}");
            }
        }
    }

    fn cmd_go(&mut self, args: &str, out: &mut dyn Write) {
        let tokens: Vec<&str> = args.split_whitespace().collect();
        let mut depth = DEFAULT_DEPTH;
        let mut movetime: Option<Duration> = None;
        let mut infinite = false;
        let mut i = 0;
        while i < tokens.len() {
            match tokens[i] {
                "depth" if i + 1 < tokens.len() => {
                    depth = tokens[i + 1].parse().unwrap_or(DEFAULT_DEPTH);
                    i += 2;
                }
                "movetime" if i + 1 < tokens.len() => {
                    movetime = tokens[i + 1].parse::<u64>().ok().map(Duration::from_millis);
                    i += 2;
                }
                "infinite" => {
                    infinite = true;
                    i += 1;
                }
                _ => i += 1,
            }
        }
        if infinite {
            movetime = None;
            depth = 64;
        }

        let game = self.game.clone();
        let threads = self.threads;
        let opts = self.opts;
        let stop = Arc::clone(&self.stop);
        let tt = Arc::clone(&self.tt);
        let started = Instant::now();
        let deadline = movetime.map(|d| started + d);
        // Info lines are written by the worker through a channel of strings so stdout stays ordered.
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let handle = std::thread::spawn(move || {
            let control = Control { stop: &stop, deadline, eval: &evaluate };
            let mut last: Option<Move> = None;
            let res = search_with(&game, depth, threads, &control, opts, &tt, |r| {
                let kind = score_text(r.score, game.team_to_move());
                let ms = started.elapsed().as_millis().max(1);
                let _ = tx.send(format!(
                    "info depth {} seldepth {} score {} nodes {} nps {} time {} pv {}",
                    r.depth,
                    r.seldepth,
                    kind,
                    r.nodes,
                    u128::from(r.nodes) * 1000 / ms,
                    ms,
                    r.best.as_ref().map(move_text).unwrap_or_default()
                ));
            });
            if res.best.is_some() {
                last = res.best.clone();
            }
            let text = last.as_ref().map(move_text).unwrap_or_else(|| "0000".into());
            let _ = tx.send(format!("bestmove {text}"));
        });
        // Flush worker output on a separate thread so `go` returns at once.
        let stdout_done = std::thread::spawn(move || {
            let mut stdout = io::stdout();
            for line in rx {
                let _ = writeln!(stdout, "{line}");
                let _ = stdout.flush();
            }
        });
        self.worker = Some(handle);
        drop(stdout_done);
        let _ = out;
    }
}

fn score_text(score: i32, to_move_team: u8) -> String {
    let side = if to_move_team == 1 { score } else { -score };
    if side.abs() >= MATE - 200 {
        let plies = MATE - side.abs();
        let moves = (plies + 1) / 2;
        format!("mate {}", if side > 0 { moves } else { -moves })
    } else {
        format!("cp {side}")
    }
}

fn apply_moves(mut game: Game, text: &str) -> Result<Game, String> {
    if text.is_empty() {
        return Ok(game);
    }
    if text.contains('|') {
        let (a, b) = text.split_once('|').ok_or("per-board form needs one |")?;
        let mut queues = [
            a.split_whitespace().map(str::to_string).collect::<Vec<_>>(),
            b.split_whitespace().map(str::to_string).collect::<Vec<_>>(),
        ];
        let mut cursor = [0usize; 2];
        loop {
            let (board, _) = game.seat_to_move();
            if cursor[board] >= queues[board].len() {
                if cursor[1 - board] < queues[1 - board].len() {
                    return Err(format!(
                        "per-board lists do not match the fixed ply order (board {} has no move for its turn)",
                        if board == 0 { "a" } else { "b" }
                    ));
                }
                break;
            }
            let token = std::mem::take(&mut queues[board][cursor[board]]);
            cursor[board] += 1;
            game = play(&game, &token)?;
        }
        Ok(game)
    } else {
        for token in text.split_whitespace() {
            game = play(&game, token)?;
        }
        Ok(game)
    }
}

fn play(game: &Game, token: &str) -> Result<Game, String> {
    let (board, _) = game.seat_to_move();
    let uci = UciMove::from_str(token).map_err(|_| format!("bad move {token}"))?;
    let m = uci
        .to_move(&game.boards[board])
        .map_err(|_| format!("illegal move {token}"))?;
    if !game.legal_moves().contains(&m) {
        return Err(format!("illegal move {token}"));
    }
    Ok(game.push(m))
}

pub fn run_stdin() -> i32 {
    let mut engine = Engine::new();
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if !engine.handle(&line, &mut stdout) {
            break;
        }
    }
    engine.stop_worker();
    0
}
