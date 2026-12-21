//! The TT and ordering heuristics must not change the fixed-depth minimax value. Up to depth 4
//! each seat moves at most once, so there are no transpositions inside one search and the TT
//! only reorders moves: scores must match plain alpha-beta exactly.

use bughouse_uci::eval::{evaluate, evaluate_material};
use bughouse_uci::game::{Game, MATE};
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable};
use shakmaty::CastlingMode;
use std::sync::atomic::AtomicBool;

const POSITIONS: [&str; 4] = [
    "rnbqkbnr/1pp1pp1p/p7/3p2p1/5PP1/3PP2B/PPPB3P/RN1QK1NR[] b KQkq - 1 6 | r2qkbnr/p1pbpppp/1p3n2/3p4/2B1P3/2P2N2/PP1P1PPP/RNBQK2R[] w KQkq - 5 6",
    "r1b1kb1r/pppqpp1p/2n2P1n/3p4/QP4p1/2P3PP/P2PPP2/RNB1KBNR[] b KQkq - 1 8 | r1bqkbnr/p1ppp3/1p3p1p/8/1nP1P1p1/2N3P1/P2P1P1P/R1BQKBNR[p] w KQkq - 0 8",
    "1nbqkbnr/1p1pp1p1/r1p5/p1Q2p1p/3P4/N1P3P1/PP2PP1P/R1B1KBNR[] b KQk - 1 7 | rnbqk1nr/2ppp3/p5pb/1p3p1p/4PP1P/3P4/PPPNQ1P1/R1B1KBNR[] w KQkq - 1 7",
    "rnbqkbnr/1p3ppp/2pp4/p1p4q/8/1P2p3/P1PNPPPP/R1BK1BNR[] w kq - 2 9 | 1nbqkbnr/1r1pp1pp/1p2Np2/p1pPQ3/P2P4/8/RPP1PPPP/1NBQKB1R[] w Kk - 1 9",
];

fn game(line: &str) -> Game {
    let (a, b) = line.split_once('|').unwrap();
    Game::from_fens(a.trim(), b.trim()).unwrap()
}

fn score(g: &Game, depth: u32, threads: usize, opts: Options, eval: &(dyn Fn(&Game) -> i32 + Sync)) -> i32 {
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval };
    let tt = TranspositionTable::new(4);
    search_with(g, depth, threads, &control, opts, &tt, |_| {}).score
}

#[test]
fn heuristics_keep_fixed_depth_score() {
    for line in POSITIONS {
        let g = game(line);
        for depth in [2, 3] {
            let plain = score(&g, depth, 1, Options::plain(), &evaluate);
            let full = score(&g, depth, 1, no_lmr(), &evaluate);
            assert_eq!(plain, full, "depth {depth} on {line}");
        }
    }
}

#[test]
fn heuristics_keep_fixed_depth_score_depth4_threads() {
    // Material eval keeps this fast; several threads share the TT and the root bounds.
    let g = game(POSITIONS[0]);
    let plain = score(&g, 4, 1, Options::plain(), &evaluate_material);
    let full = score(&g, 4, 3, no_lmr(), &evaluate_material);
    assert_eq!(plain, full);
}

#[test]
fn reused_table_still_finds_mate() {
    let a = "6k1/5ppp/8/8/8/8/8/3R2K1 w - - 0 1";
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
    let g = Game::from_fens(a, start).unwrap();
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &evaluate };
    let tt = TranspositionTable::new(4);
    for _ in 0..2 {
        let res = search_with(&g, 4, 2, &control, Options::default(), &tt, |_| {});
        let mv = res.best.map(|m| m.to_uci(CastlingMode::Standard).to_string());
        assert_eq!(mv.as_deref(), Some("d1d8"));
        // Mate on the first ply: the mated node is at ply 1. A TT hit must not shift the distance.
        assert_eq!(res.score, MATE - 1);
    }
}

/// Default options without late move reductions, which change fixed-depth scores by design.
fn no_lmr() -> Options {
    Options::parse("nolmr").unwrap()
}
