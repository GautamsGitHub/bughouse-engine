//! Benchmark helper.
//!   bench gen <count> <seed> <max_ply>            write positions "fenA | fenB" to stdout
//!   bench movegen <file> <reps>                    legal-move generation throughput
//!   bench search <file> <depth> <threads>          search nodes/sec over positions
//!   bench detail <file> <depth> <threads>          per-position best move, score, nodes, time
//!   bench prof <file> <reps>                       cost of legal_moves, evaluate, hash, push
//!   bench match <openings> <games> <movetime-ms> <workers> <max-plies> <optsA> <optsB>
//!                                                  play two search option sets against each other
//! BUGHOUSE_ORDER (sym, skew, mix, delay) sets the timing of loaded positions (default: the engine's).
//! BENCH_MOVETIME_MS (detail only) limits the time per position; <depth> is then an upper limit.
//! BENCH_OPTS (search, detail) sets search options, e.g. "qsp" or "plain,nott"; see Options::parse.
//! BENCH_HASH_MB (search, detail, match) sets the TT size per engine (default DEFAULT_HASH_MB, 16).
//! BENCH_THREADS (match only) sets the search threads per engine (default 1). Each worker plays
//! one game at a time and only the side to move searches, so a match uses about workers x threads.
use std::io::{self, BufRead, Write};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use bughouse_uci::game::{Game, Timing};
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
            Game::from_fens_timed(a.trim(), b.trim(), Timing::from_env()).unwrap()
        })
        .collect()
}

/// TT size from BENCH_HASH_MB (default DEFAULT_HASH_MB).
fn hash_mb() -> usize {
    std::env::var("BENCH_HASH_MB").map(|v| v.parse().expect("BENCH_HASH_MB")).unwrap_or(DEFAULT_HASH_MB)
}

/// Threads per engine in `bench match`, from BENCH_THREADS (default 1).
fn match_threads() -> usize {
    std::env::var("BENCH_THREADS").map(|v| v.parse().expect("BENCH_THREADS")).unwrap_or(1)
}

/// Search options from the BENCH_OPTS environment variable, e.g. "plain" or "nott,nopvs".
fn opts() -> Options {
    Options::parse(&std::env::var("BENCH_OPTS").unwrap_or_default()).expect("BENCH_OPTS")
}

/// One game: team 1 searches with `opts[0]`, team 2 with `opts[1]`, both with `evaluate` and a
/// fixed time per move. Returns the result for team 1 (+1, 0, -1) and the plies played.
fn play_options_game(
    opening: &Game,
    opts: [Options; 2],
    movetime: std::time::Duration,
    max_plies: usize,
) -> (i32, usize) {
    let mut game = opening.clone();
    let tts = [TranspositionTable::new(hash_mb()), TranspositionTable::new(hash_mb())];
    let threads = match_threads();
    for plies in 0..max_plies {
        if let Some(result) = game.result {
            return (result.signum(), plies);
        }
        let side = usize::from(game.team_to_move() == 2);
        let stop = AtomicBool::new(false);
        let control = Control { stop: &stop, deadline: Some(Instant::now() + movetime), eval: &evaluate };
        let res = search_with(&game, 64, threads, &control, opts[side], &tts[side], |_| {});
        match res.best {
            Some(m) => game = game.play_real(res.best_board, m).expect("the search returns legal moves"),
            // Under Delay: the side to move is stuck and cannot be saved. The score says who won.
            None => return (res.score.signum(), plies),
        }
    }
    (0, max_plies)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("match") => {
            // bench match <openings> <games> <movetime-ms> <workers> <max-plies> <optsA> <optsB>
            let openings = load(&args[2]);
            let games: usize = args[3].parse().unwrap();
            let movetime = std::time::Duration::from_millis(args[4].parse().unwrap());
            let workers: usize = args[5].parse().unwrap();
            let max_plies: usize = args[6].parse().unwrap();
            let a = Options::parse(&args[7]).unwrap();
            let b = Options::parse(&args[8]).unwrap();
            let next = std::sync::atomic::AtomicUsize::new(0);
            let score = std::sync::Mutex::new((0usize, 0usize, 0usize));
            // A's result (+1, 0, -1) per game index, for the paired statistics.
            let results = std::sync::Mutex::new(vec![None::<i32>; games]);
            std::thread::scope(|scope| {
                for _ in 0..workers.max(1) {
                    scope.spawn(|| loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= games {
                            break;
                        }
                        let opening = &openings[(i / 2) % openings.len()];
                        // A plays team 1 on even games, team 2 on odd games.
                        let a_team1 = i % 2 == 0;
                        let opts = if a_team1 { [a, b] } else { [b, a] };
                        let (r, plies) = play_options_game(opening, opts, movetime, max_plies);
                        let r_a = if a_team1 { r } else { -r };
                        results.lock().unwrap()[i] = Some(r_a);
                        let mut s = score.lock().unwrap();
                        match r_a {
                            1 => s.0 += 1,
                            0 => s.1 += 1,
                            _ => s.2 += 1,
                        }
                        println!("game {i}: A {} in {plies} plies (W {} D {} L {})",
                            ["loses", "draws", "wins"][(r_a + 1) as usize], s.0, s.1, s.2);
                        let _ = io::stdout().flush();
                    });
                }
            });
            let (w, d, l) = score.into_inner().unwrap();
            let n = (w + d + l) as f64;
            let p = (w as f64 + 0.5 * d as f64) / n;
            // 95% interval from the per-game score variance.
            let var = (w as f64 * (1.0 - p).powi(2) + d as f64 * (0.5 - p).powi(2) + l as f64 * p.powi(2)) / n;
            let se = (var / n).sqrt();
            let elo = |p: f64| -400.0 * (1.0 / p.clamp(1e-3, 1.0 - 1e-3) - 1.0).log10();
            println!(
                "A {} vs B {}: W {w} D {d} L {l}, score {p:.3} +/- {:.3}, Elo {:+.0} [{:+.0}, {:+.0}]",
                args[7], args[8], 1.96 * se, elo(p), elo(p - 1.96 * se), elo(p + 1.96 * se)
            );
            // Paired (pentanomial) statistics: games 2k and 2k+1 share an opening with the teams
            // swapped, and the pair is the sample. This removes most of the fixed-order team bias.
            let results = results.into_inner().unwrap();
            let pairs: Vec<i32> = results
                .chunks(2)
                .filter_map(|c| match c {
                    [Some(x), Some(y)] => Some(x + y + 2), // A's half-points over the pair, 0..=4
                    _ => None,
                })
                .collect();
            if !pairs.is_empty() {
                let mut penta = [0usize; 5];
                for &q in &pairs {
                    penta[q as usize] += 1;
                }
                let np = pairs.len() as f64;
                let ps: Vec<f64> = pairs.iter().map(|&q| q as f64 / 4.0).collect();
                let pm = ps.iter().sum::<f64>() / np;
                let pse = (ps.iter().map(|x| (x - pm).powi(2)).sum::<f64>() / np / np).sqrt();
                // Points won by team 1 whichever option set held it (fixed-order bias).
                let team1 = results
                    .chunks(2)
                    .filter_map(|c| match c {
                        [Some(x), Some(y)] => Some((x + 1) as f64 + (1 - y) as f64),
                        _ => None,
                    })
                    .sum::<f64>()
                    / (4.0 * np);
                println!(
                    "paired: {} pairs, penta {penta:?}, score {pm:.3} +/- {:.3}, Elo {:+.0} [{:+.0}, {:+.0}], team1 {:.0}%",
                    pairs.len(), 1.96 * pse, elo(pm), elo(pm - 1.96 * pse), elo(pm + 1.96 * pse), team1 * 100.0
                );
            }
        }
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
                let tt = TranspositionTable::new(hash_mb());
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
            let movetime = std::env::var("BENCH_MOVETIME_MS")
                .ok()
                .map(|v| std::time::Duration::from_millis(v.parse().expect("BENCH_MOVETIME_MS")));
            let mut nodes = 0u64;
            let start = Instant::now();
            for (i, g) in games.iter().enumerate() {
                let t = Instant::now();
                let control = Control { stop: &stop, deadline: movetime.map(|d| t + d), eval: &evaluate };
                let tt = TranspositionTable::new(hash_mb());
                let res = search_with(g, depth, threads, &control, opts(), &tt, |_| {});
                nodes += res.nodes;
                let mv = res
                    .best
                    .as_ref()
                    .map(|m| {
                        let text = m.to_uci(shakmaty::CastlingMode::Standard);
                        if g.timing == Timing::Delay { format!("{}:{text}", ["A", "B"][res.best_board]) } else { text.to_string() }
                    })
                    .unwrap_or_else(|| "-".into());
                println!(
                    "{i:3} {mv:8} {:7} {:10} {:8.3} depth {} sel {} q {}",
                    res.score,
                    res.nodes,
                    t.elapsed().as_secs_f64(),
                    res.depth,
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
