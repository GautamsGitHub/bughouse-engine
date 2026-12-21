//! Ablation: evaluation variants played against each other at fixed depth.
//!
//! usage: ablate <openings-file[,file...]> <openings-used|all> <depth> <workers> <max-plies>
//!               <matchup ...> [--log <file>] [--standpat] [--skip <n>]
//!
//! A matchup is `CAND` (against the material-only baseline) or `CAND/BASE`. An engine spec is
//! `material`, or `default` / `off` followed by comma-separated overrides, e.g.
//! `default,king_danger=0,drop_threat=50`. The shorthand `-term` means `default,term=0`.
//! `values=P:N:B:R:Q` sets the candidate's piece values in centipawns.
//!
//! `--skip <n>` drops the first n openings, for a fresh sample (e.g. `--skip 500`).
//!
//! `--standpat` plays every game with a small reference search in this file (alpha-beta plus a
//! capture quiescence that may stand pat) instead of the engine's search. The engine's quiescence
//! has no stand-pat, so it must make a capture whenever one exists, which can bury eval terms in
//! noise; comparing the two shows whether a result depends on that.
//!
//! Fixed depth, single thread per game: every game is deterministic. Each opening is played twice
//! with the teams swapped, and the pair is the unit of the pentanomial statistics: the pair score
//! (0, 0.5, ..., 2) removes most of the variance that comes from lopsided openings.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use bughouse_uci::eval::{evaluate_material, evaluate_with, Weights};
use bughouse_uci::game::Game;
use bughouse_uci::search::{search, Control};

#[derive(Clone, Debug)]
enum Engine {
    Material,
    Weighted(Weights),
}

impl Engine {
    fn eval(&self, g: &Game) -> i32 {
        match self {
            Engine::Material => evaluate_material(g),
            Engine::Weighted(w) => evaluate_with(g, w),
        }
    }
}

fn set_term(w: &mut Weights, term: &str, value: i32) {
    let field = match term {
        "pocket_wait" => &mut w.pocket_wait,
        "pocket_pawn" => &mut w.pocket_pawn,
        "centre" => &mut w.centre,
        "mobility" => &mut w.mobility,
        "bishop_pair" => &mut w.bishop_pair,
        "rook_files" => &mut w.rook_files,
        "passed" => &mut w.passed,
        "structure" => &mut w.structure,
        "shelter" => &mut w.shelter,
        "king_danger" => &mut w.king_danger,
        "drop_threat" => &mut w.drop_threat,
        "drop_danger" => &mut w.drop_danger,
        "phase_board" => &mut w.phase_board,
        "pocket_bonus" => &mut w.pocket_bonus,
        "safe_checks" => &mut w.safe_checks,
        "boxed_king" => &mut w.boxed_king,
        _ => panic!("unknown term {term:?}"),
    };
    *field = value;
}

fn parse_engine(spec: &str) -> Engine {
    if spec == "material" {
        return Engine::Material;
    }
    if let Some(term) = spec.strip_prefix('-') {
        let mut w = Weights::DEFAULT;
        set_term(&mut w, term, 0);
        return Engine::Weighted(w);
    }
    let mut parts = spec.split(',');
    let mut w = match parts.next() {
        Some("default") => Weights::DEFAULT,
        Some("off") => Weights::OFF,
        other => panic!("engine spec must start with material, default or off: {other:?}"),
    };
    for p in parts {
        let (term, value) = p.split_once('=').unwrap_or_else(|| panic!("bad override {p:?}"));
        if term == "values" {
            // values=P:N:B:R:Q in centipawns
            let v: Vec<i32> = value.split(':').map(|x| x.parse().expect("piece value")).collect();
            w.values = v.try_into().expect("five piece values");
        } else {
            set_term(&mut w, term, value.parse().expect("override value"));
        }
    }
    Engine::Weighted(w)
}

/// Points for the candidate: 2 = win, 1 = draw, 0 = loss (half-points, to stay integral).
fn play_game(
    opening: &Game,
    cand_team: u8,
    cand: &Engine,
    base: &Engine,
    depth: u32,
    max_plies: usize,
    standpat: bool,
) -> (u8, usize) {
    let ce = |g: &Game| cand.eval(g);
    let be = |g: &Game| base.eval(g);
    let mut game = opening.clone();
    let mut plies = 0;
    loop {
        if let Some(result) = game.result {
            let winner = match result.signum() {
                1 => 1,
                -1 => 2,
                _ => return (1, plies),
            };
            return (if winner == cand_team { 2 } else { 0 }, plies);
        }
        if plies >= max_plies {
            return (1, plies);
        }
        let eval: &(dyn Fn(&Game) -> i32 + Sync) = if game.team_to_move() == cand_team { &ce } else { &be };
        let best = if standpat {
            reference::best_move(&game, depth, eval)
        } else {
            let stop = AtomicBool::new(false);
            let control = Control { stop: &stop, deadline: None, eval };
            search(&game, depth, 1, &control, |_| {}).best
        };
        match best {
            Some(m) => game = game.push(m),
            None => return (1, plies),
        }
        plies += 1;
    }
}

/// Reference search for `--standpat`: plain team minimax with alpha-beta, captures first, and a
/// quiescence search where the side to move may stand pat on the static evaluation.
mod reference {
    use bughouse_uci::game::Game;
    use shakmaty::{Move, MoveList, Role};

    const INF: i32 = 1_000_000_000;
    const QPLIES: u32 = 8;

    fn victim(role: Role) -> i32 {
        match role {
            Role::Pawn => 100,
            Role::Knight => 320,
            Role::Bishop => 330,
            Role::Rook => 500,
            Role::Queen => 900,
            Role::King => 0,
        }
    }

    fn order(moves: &mut MoveList) {
        moves.sort_by_cached_key(|m| match m {
            Move::Normal { capture: Some(role), .. } => -victim(*role),
            Move::EnPassant { .. } => -1,
            Move::Put { .. } => 1,
            _ => 0,
        });
    }

    fn terminal(result: i32, ply: i32) -> i32 {
        result - result.signum() * ply
    }

    fn quiesce(g: &Game, mut alpha: i32, mut beta: i32, ply: i32, q: u32, eval: &dyn Fn(&Game) -> i32) -> i32 {
        if let Some(r) = g.result {
            return terminal(r, ply);
        }
        let stand = eval(g);
        if q >= QPLIES {
            return stand;
        }
        let max = g.team_to_move() == 1;
        let mut best = stand;
        if max {
            alpha = alpha.max(best);
        } else {
            beta = beta.min(best);
        }
        if alpha >= beta {
            return best;
        }
        let mut caps: MoveList = g
            .legal_moves()
            .into_iter()
            .filter(|m| matches!(m, Move::Normal { capture: Some(_), .. } | Move::EnPassant { .. }))
            .collect();
        order(&mut caps);
        for m in caps {
            let s = quiesce(&g.push(m), alpha, beta, ply + 1, q + 1, eval);
            if max {
                best = best.max(s);
                alpha = alpha.max(best);
            } else {
                best = best.min(s);
                beta = beta.min(best);
            }
            if alpha >= beta {
                break;
            }
        }
        best
    }

    fn alphabeta(g: &Game, depth: u32, mut alpha: i32, mut beta: i32, ply: i32, eval: &dyn Fn(&Game) -> i32) -> i32 {
        if let Some(r) = g.result {
            return terminal(r, ply);
        }
        if depth == 0 {
            return quiesce(g, alpha, beta, ply, 0, eval);
        }
        let mut moves = g.legal_moves();
        if moves.is_empty() {
            return eval(g);
        }
        order(&mut moves);
        let max = g.team_to_move() == 1;
        let mut best = if max { -INF } else { INF };
        for m in moves {
            let s = alphabeta(&g.push(m), depth - 1, alpha, beta, ply + 1, eval);
            if max {
                best = best.max(s);
                alpha = alpha.max(best);
            } else {
                best = best.min(s);
                beta = beta.min(best);
            }
            if alpha >= beta {
                break;
            }
        }
        best
    }

    pub fn best_move(g: &Game, depth: u32, eval: &dyn Fn(&Game) -> i32) -> Option<Move> {
        let mut moves = g.legal_moves();
        order(&mut moves);
        let max = g.team_to_move() == 1;
        let (mut alpha, mut beta) = (-INF, INF);
        let mut best: Option<(i32, Move)> = None;
        for m in moves {
            let s = alphabeta(&g.push(m.clone()), depth.max(1) - 1, alpha, beta, 1, eval);
            let better = match &best {
                None => true,
                Some((b, _)) => (max && s > *b) || (!max && s < *b),
            };
            if better {
                best = Some((s, m));
                if max {
                    alpha = s;
                } else {
                    beta = s;
                }
            }
        }
        best.map(|(_, m)| m)
    }
}

fn elo(score: f64) -> f64 {
    let s = score.clamp(1e-6, 1.0 - 1e-6);
    -400.0 * (1.0 / s - 1.0).log10()
}

/// Elo and the half-width of its 95% interval, from a mean score and its standard error.
fn elo_ci(score: f64, se: f64) -> (f64, f64) {
    let lo = elo(score - 1.96 * se);
    let hi = elo(score + 1.96 * se);
    (elo(score), (hi - lo) / 2.0)
}

struct Summary {
    line: String,
}

/// `pairs[i]` holds the candidate's half-points (0..=2) as team 1 and as team 2 on opening i.
fn summarise(name: &str, pairs: &[[u8; 2]], plies: &[usize], max_plies: usize) -> Summary {
    let games: Vec<f64> = pairs.iter().flat_map(|p| p.iter().map(|&x| x as f64 / 2.0)).collect();
    let n = games.len() as f64;
    let (w, d, l) = pairs.iter().flatten().fold((0, 0, 0), |(w, d, l), &x| match x {
        2 => (w + 1, d, l),
        1 => (w, d + 1, l),
        _ => (w, d, l + 1),
    });
    let score = games.iter().sum::<f64>() / n;
    // Trinomial: games treated as independent.
    let var = games.iter().map(|x| (x - score).powi(2)).sum::<f64>() / n;
    let (e, tri) = elo_ci(score, (var / n).sqrt());
    // Pentanomial: the pair is the sample.
    let mut penta = [0usize; 5];
    let pair_scores: Vec<f64> = pairs
        .iter()
        .map(|p| {
            let s = (p[0] + p[1]) as usize;
            penta[s] += 1;
            s as f64 / 4.0
        })
        .collect();
    let np = pair_scores.len() as f64;
    let pvar = pair_scores.iter().map(|x| (x - score).powi(2)).sum::<f64>() / np;
    let (_, pent) = elo_ci(score, (pvar / np).sqrt());
    // Likelihood of superiority from the pair statistics (normal approximation).
    let z = (score - 0.5) / (pvar / np).sqrt().max(1e-9);
    let los = 0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2));
    let capped = plies.iter().filter(|&&p| p >= max_plies).count();
    // Share of points won by team 1 whichever engine held it: shows the fixed-order team bias.
    let team1 = pairs.iter().map(|p| (p[0] + 2 - p[1]) as f64).sum::<f64>() / (4.0 * np);
    let avg_plies = plies.iter().sum::<usize>() as f64 / plies.len() as f64;
    Summary {
        line: format!(
            "{name:<40} n {:>4} | W {w:>4} D {d:>3} L {l:>4} | score {score:.3} | Elo {e:+5.0} +/- {tri:>3.0} (tri) +/- {pent:>3.0} (penta) | LOS {:>5.1}% | penta {penta:?} | team1 {:.0}% | plies {avg_plies:.0}, {capped} capped",
            games.len(),
            los * 100.0,
            team1 * 100.0,
        ),
    }
}

/// Abramowitz-Stegun 7.1.26, good to 1.5e-7.
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.3275911 * x.abs());
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592)
            * t
            * (-x * x).exp();
    if x >= 0.0 { y } else { -y }
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    let mut log: Option<std::fs::File> = None;
    if let Some(i) = args.iter().position(|a| a == "--log") {
        log = Some(std::fs::File::create(&args[i + 1]).expect("log file"));
        args.drain(i..=i + 1);
    }
    let mut skip = 0;
    if let Some(i) = args.iter().position(|a| a == "--skip") {
        skip = args[i + 1].parse().expect("--skip <openings>");
        args.drain(i..=i + 1);
    }
    let standpat = if let Some(i) = args.iter().position(|a| a == "--standpat") {
        args.remove(i);
        true
    } else {
        false
    };
    if args.len() < 7 {
        eprintln!(
            "usage: ablate <openings-file[,file...]> <openings-used|all> <depth> <workers> <max-plies> <matchup ...> [--log <file>] [--standpat] [--skip <n>]"
        );
        std::process::exit(2);
    }
    let mut openings: Vec<Game> = Vec::new();
    for path in args[1].split(',') {
        for l in std::io::BufReader::new(std::fs::File::open(path).expect("openings file")).lines() {
            let l = l.unwrap();
            if l.trim().is_empty() {
                continue;
            }
            let (a, b) = l.split_once('|').expect("fenA | fenB");
            openings.push(Game::from_fens(a.trim(), b.trim()).expect("opening FEN"));
        }
    }
    openings.drain(..skip.min(openings.len()));
    if args[2] != "all" {
        openings.truncate(args[2].parse().expect("openings-used"));
    }
    let depth: u32 = args[3].parse().expect("depth");
    let workers: usize = args[4].parse().expect("workers");
    let max_plies: usize = args[5].parse().expect("max-plies");
    let matchups: Vec<(String, Engine, Engine)> = args[6..]
        .iter()
        .map(|m| {
            let (c, b) = m.split_once('/').unwrap_or((m, "material"));
            (m.clone(), parse_engine(c), parse_engine(b))
        })
        .collect();

    // Jobs ordered opening-major so partial runs stay balanced across matchups.
    let jobs: Vec<(usize, usize, u8)> = (0..openings.len())
        .flat_map(|o| (0..matchups.len()).flat_map(move |m| [(m, o, 1u8), (m, o, 2u8)]))
        .collect();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    // results[matchup][opening] = [team1 points, team2 points, plies1, plies2]
    let results: Mutex<Vec<Vec<[usize; 4]>>> = Mutex::new(vec![vec![[0; 4]; openings.len()]; matchups.len()]);
    let log = Mutex::new(log);
    let started = Instant::now();

    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            scope.spawn(|| loop {
                let j = next.fetch_add(1, Ordering::Relaxed);
                if j >= jobs.len() {
                    break;
                }
                let (m, o, team) = jobs[j];
                let (pts, plies) = play_game(&openings[o], team, &matchups[m].1, &matchups[m].2, depth, max_plies, standpat);
                {
                    let mut r = results.lock().unwrap();
                    let t = (team - 1) as usize;
                    r[m][o][t] = pts as usize;
                    r[m][o][2 + t] = plies;
                }
                if let Some(f) = log.lock().unwrap().as_mut() {
                    let _ = writeln!(f, "{}\t{o}\t{team}\t{pts}\t{plies}", matchups[m].0);
                }
                let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                if k % 50 == 0 {
                    eprintln!("{k}/{} games, {:.0}s", jobs.len(), started.elapsed().as_secs_f64());
                }
            });
        }
    });

    let results = results.into_inner().unwrap();
    println!(
        "depth {depth}{}, {} openings x 2 colours per matchup, max {max_plies} plies, {:.0}s",
        if standpat { " (reference search with stand-pat)" } else { " (engine search)" },
        openings.len(),
        started.elapsed().as_secs_f64()
    );
    for ((name, _, _), per_opening) in matchups.iter().zip(results.iter()) {
        let pairs: Vec<[u8; 2]> = per_opening.iter().map(|r| [r[0] as u8, r[1] as u8]).collect();
        let plies: Vec<usize> = per_opening.iter().flat_map(|r| [r[2], r[3]]).collect();
        println!("{}", summarise(name, &pairs, &plies, max_plies).line);
    }
}
