//! Benchmark helper.
//!   bench gen <count> <seed> <max_ply>            write positions "fenA | fenB" to stdout
//!   bench movegen <file> <reps>                    legal-move generation throughput
//!   bench search <file> <depth> <threads>          search nodes/sec over positions
//!   bench detail <file> <depth> <threads>          per-position best move, score, nodes, time
use std::io::{self, BufRead, Write};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use bughouse_uci::game::Game;
use bughouse_uci::eval::evaluate;
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable, DEFAULT_HASH_MB};
use shakmaty::{fen::Fen, EnPassantMode, Position};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn fen_of(game: &Game) -> String {
    let a = Fen::from_position(&game.boards[0], EnPassantMode::Legal);
    let b = Fen::from_position(&game.boards[1], EnPassantMode::Legal);
    format!("{a} | {b}")
}

fn load(path: &str) -> Vec<Game> {
    let file = std::fs::File::open(path).expect("positions file");
    io::BufReader::new(file)
        .lines()
        .map(|l| {
            let l = l.unwrap();
            let (a, b) = l.split_once('|').unwrap();
            Game::from_fens(a.trim(), b.trim()).unwrap()
        })
        .collect()
}

/// Search options from the BENCH_OPTS environment variable, e.g. "plain" or "nott,nopvs".
fn opts() -> Options {
    Options::parse(&std::env::var("BENCH_OPTS").unwrap_or_default()).expect("BENCH_OPTS")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("gen") => {
            let count: usize = args[2].parse().unwrap();
            let mut rng = Lcg(args[3].parse().unwrap());
            let max_ply: usize = args[4].parse().unwrap();
            let mut out = io::stdout().lock();
            let mut written = 0;
            while written < count {
                let mut game = Game::start();
                let target = 8 + (rng.next() as usize % (max_ply - 8 + 1));
                let mut ok = true;
                for _ in 0..target {
                    let moves = game.legal_moves();
                    if moves.is_empty() || game.result.is_some() {
                        ok = false;
                        break;
                    }
                    let m = moves[rng.next() as usize % moves.len()].clone();
                    game = game.push(m);
                }
                if ok && game.result.is_none() && !game.legal_moves().is_empty() {
                    writeln!(out, "{}", fen_of(&game)).unwrap();
                    written += 1;
                }
            }
        }
        Some("movegen") => {
            let games = load(&args[2]);
            let reps: usize = args[3].parse().unwrap();
            let mut total = 0usize;
            let start = Instant::now();
            for _ in 0..reps {
                for g in &games {
                    for b in &g.boards {
                        total += b.legal_moves().len();
                    }
                }
            }
            let secs = start.elapsed().as_secs_f64();
            let calls = (reps * games.len() * 2) as f64;
            println!(
                "movegen: {:.0} board-calls/s, {:.0} moves/s, {:.3} s, avg {:.1} legal moves/board",
                calls / secs,
                total as f64 / secs,
                secs,
                total as f64 / calls
            );
        }
        Some("prof") => {
            // Cost of the per-node primitives over every legal child of each position.
            let games = load(&args[2]);
            let reps: usize = args[3].parse().unwrap();
            let children: Vec<Game> = games
                .iter()
                .flat_map(|g| g.legal_moves().into_iter().map(|m| g.push(m)).collect::<Vec<_>>())
                .collect();
            let moves: Vec<(Game, shakmaty::Move)> = games
                .iter()
                .flat_map(|g| g.legal_moves().into_iter().map(|m| (g.clone(), m)).collect::<Vec<_>>())
                .collect();
            let time = |label: &str, n: usize, f: &mut dyn FnMut() -> u64| {
                let t = Instant::now();
                let mut sink = 0u64;
                for _ in 0..reps {
                    sink = sink.wrapping_add(f());
                }
                let ns = t.elapsed().as_nanos() as f64 / (reps * n) as f64;
                println!("{label:12} {ns:8.0} ns/call  (sink {sink})");
            };
            let n = children.len();
            time("legal_moves", n, &mut || children.iter().map(|c| c.legal_moves().len() as u64).sum());
            time("evaluate", n, &mut || children.iter().map(|c| evaluate(c) as u64).sum());
            time("hash", n, &mut || children.iter().map(|c| c.hash_from_scratch()).sum());
            let quiet: Vec<_> = moves.iter().filter(|(_, m)| !m.is_capture()).collect();
            let caps: Vec<_> = moves.iter().filter(|(_, m)| m.is_capture()).collect();
            time("push quiet", quiet.len(), &mut || quiet.iter().map(|(g, m)| g.push(*m).phase as u64).sum());
            time("push capture", caps.len(), &mut || caps.iter().map(|(g, m)| g.push(*m).phase as u64).sum());
            time("clone", n, &mut || children.iter().map(|c| c.clone().phase as u64).sum());
        }
        Some("search") => {
            let games = load(&args[2]);
            let depth: u32 = args[3].parse().unwrap();
            let threads: usize = args[4].parse().unwrap();
            let stop = AtomicBool::new(false);
            let control = Control { stop: &stop, deadline: None, eval: &evaluate };
            let mut nodes = 0u64;
            let start = Instant::now();
            for g in &games {
                let tt = TranspositionTable::new(DEFAULT_HASH_MB);
                let res = search_with(g, depth, threads, &control, opts(), &tt, |_| {});
                nodes += res.nodes;
            }
            let secs = start.elapsed().as_secs_f64();
            println!(
                "search depth {depth} threads {threads}: {} positions, {} nodes, {:.3} s, {:.0} nps",
                games.len(),
                nodes,
                secs,
                nodes as f64 / secs
            );
        }
        Some("detail") => {
            let games = load(&args[2]);
            let depth: u32 = args[3].parse().unwrap();
            let threads: usize = args[4].parse().unwrap();
            let stop = AtomicBool::new(false);
            let control = Control { stop: &stop, deadline: None, eval: &evaluate };
            let mut nodes = 0u64;
            let start = Instant::now();
            for (i, g) in games.iter().enumerate() {
                let t = Instant::now();
                let tt = TranspositionTable::new(DEFAULT_HASH_MB);
                let res = search_with(g, depth, threads, &control, opts(), &tt, |_| {});
                nodes += res.nodes;
                let mv = res
                    .best
                    .as_ref()
                    .map(|m| m.to_uci(shakmaty::CastlingMode::Standard).to_string())
                    .unwrap_or_else(|| "-".into());
                println!(
                    "{i:3} {mv:8} {:7} {:10} {:8.3} sel {} q {}",
                    res.score,
                    res.nodes,
                    t.elapsed().as_secs_f64(),
                    res.seldepth,
                    res.qnodes
                );
            }
            println!(
                "total depth {depth} threads {threads}: {} positions, {} nodes, {:.3} s",
                games.len(),
                nodes,
                start.elapsed().as_secs_f64()
            );
        }
        _ => eprintln!("usage: bench gen|movegen|search|detail ..."),
    }
}
