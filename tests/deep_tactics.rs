//! Harder drop tactics (mates in 2-3 by drop checks, a fork a few plies deep) for the depth work:
//! reports, per option set, the first depth and the nodes and time it takes to find the solution.
//! Run with `cargo test --release --test deep_tactics -- --ignored --nocapture`.

use bughouse_uci::eval::evaluate;
use bughouse_uci::game::Game;
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable};
use shakmaty::CastlingMode;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// Quiet board B, White to move (SYM: A-White moves first).
const QUIET_B: &str = "4k3/pppp4/8/8/8/8/PPPP4/4K3 w - - 0 10";
const MATE_SCORE: i32 = 90_000;

struct Case {
    name: &'static str,
    fen_a: &'static str,
    /// Solved when the search reports a forced mate for the mover (empty `moves`), or when the
    /// best move is one of `moves` with a score of at least `min_score` for the mover.
    moves: &'static [&'static str],
    min_score: i32,
}

/// Each solution was checked with `exact` (no reductions or pruning), see `reference`:
/// smothered-3 and backrank-interpose are mates found at depth 9 (N@h6, R@e8), open-king-drops and
/// pawn-shield-break mates at depth 4, and knight-fork-deep N@d6+ wins the queen (+1003).
const CASES: &[Case] = &[
    Case { name: "smothered-3", fen_a: "5rk1/5ppp/8/8/8/8/5PPP/6K1[QNN] w - - 0 10", moves: &[], min_score: 0 },
    Case { name: "backrank-interpose", fen_a: "6k1/5ppp/8/8/8/8/5PPP/6K1[RRn] w - - 0 10", moves: &[], min_score: 0 },
    Case { name: "open-king-drops", fen_a: "r1b2rk1/pp3p1p/2n3p1/8/8/8/PPP2PPP/R4RK1[QNB] w - - 0 15", moves: &[], min_score: 0 },
    Case { name: "knight-fork-deep", fen_a: "r1q1k3/8/8/8/8/8/5PPP/6K1[NN] w - - 0 20", moves: &["N@d6"], min_score: 500 },
    Case { name: "pawn-shield-break", fen_a: "5rk1/5p1p/6p1/8/8/8/5PPP/6K1[QRN] w - - 0 12", moves: &[], min_score: 0 },
];

fn solved(c: &Case, mv: &str, score: i32) -> bool {
    if c.moves.is_empty() {
        score >= MATE_SCORE
    } else {
        c.moves.contains(&mv) && score >= c.min_score
    }
}

/// First depth (up to `max_depth`, within `limit`) at which `opts` solves the case:
/// (depth, nodes, seconds, best move, score), or the last iteration's values with depth 0.
fn time_to_solve(c: &Case, opts: &str, max_depth: u32, limit: Duration) -> (u32, u64, f64, String, i32) {
    let g = Game::from_fens(c.fen_a, QUIET_B).unwrap();
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    let control = Control { stop: &stop, deadline: Some(start + limit), eval: &evaluate };
    let tt = TranspositionTable::new(16);
    let mut found: Option<(u32, u64, f64, String, i32)> = None;
    let r = search_with(&g, max_depth, 1, &control, Options::parse(opts).unwrap(), &tt, |r| {
        let mv = r.best.as_ref().map(|m| m.to_uci(CastlingMode::Standard).to_string()).unwrap_or_default();
        if found.is_none() && solved(c, &mv, r.score) {
            found = Some((r.depth, r.nodes, start.elapsed().as_secs_f64(), mv, r.score));
        }
    });
    found.unwrap_or_else(|| {
        let mv = r.best.as_ref().map(|m| m.to_uci(CastlingMode::Standard).to_string()).unwrap_or_default();
        (0, r.nodes, start.elapsed().as_secs_f64(), mv, r.score)
    })
}

fn survey_with(option_sets: &[&str], max_depth: u32, limit: Duration) {
    for c in CASES {
        for opts in option_sets {
            let (d, n, t, mv, s) = time_to_solve(c, opts, max_depth, limit);
            let verdict = if d > 0 { format!("d{d}") } else { "UNSOLVED".to_string() };
            println!("{:20} {:32} {:9} {:11} nodes {:7.2} s  {:7} {}", c.name, opts, verdict, n, t, mv, s);
        }
    }
}

/// Option sets compared: master's default, the new selectivity options, and `exact` as reference.
#[test]
#[ignore]
fn survey() {
    let sets: Vec<String> = std::env::var("TACTICS_OPTS")
        .map(|v| v.split(';').map(str::to_string).collect())
        .unwrap_or_else(|_| vec!["default".into(), "lmrgrade,lmp".into(), "lmrgrade,lmp,checkorder".into(), "lmrgrade,lmp,checkext".into()]);
    let sets: Vec<&str> = sets.iter().map(String::as_str).collect();
    survey_with(&sets, 12, Duration::from_secs(30));
}

/// Reference solutions: every case is solved by the exact search (no reductions or pruning).
#[test]
#[ignore]
fn reference() {
    survey_with(&["exact"], 12, Duration::from_secs(60));
}
