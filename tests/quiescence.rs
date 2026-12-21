//! Pending-capture tracking, the quiescence pass, and the stand-pat quiescence modes.

use bughouse_uci::eval::evaluate;
use bughouse_uci::game::{Game, SeatOrder};
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable};
use shakmaty::{uci::UciMove, CastlingMode, Color, Position};
use std::sync::atomic::AtomicBool;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";

fn play(g: &Game, uci: &str) -> Game {
    let (idx, _) = g.seat_to_move();
    let m = UciMove::from_ascii(uci.as_bytes()).unwrap().to_move(&g.boards[idx]).unwrap();
    assert!(g.legal_moves().contains(&m), "{uci} should be legal");
    g.push(m)
}

#[test]
fn capture_pending_tracks_last_move_per_board() {
    // Moves listed in the SKEW order (A-W, B-W, B-B, A-B).
    let g = Game::start_with(SeatOrder::Skew);
    let g = play(&g, "e2e4"); // A-W
    let g = play(&g, "d2d4"); // B-W
    let g = play(&g, "e7e5"); // B-B
    let g = play(&g, "d7d5"); // A-B
    assert_eq!(g.capture_pending, [false, false]);
    let g = play(&g, "e4d5"); // A-W captures
    assert_eq!(g.capture_pending, [true, false]);
    let g = play(&g, "d4e5"); // B-W captures
    assert_eq!(g.capture_pending, [true, true]);
    let g = play(&g, "b8c6"); // B-B does not recapture
    assert_eq!(g.capture_pending, [true, false]);
    let g = play(&g, "d8d5"); // A-B recaptures
    assert_eq!(g.capture_pending, [true, false]);
    let g = play(&g, "g1f3"); // A-W
    assert_eq!(g.capture_pending, [false, false]);
}

#[test]
fn pass_flips_turn_and_keeps_hash_consistent() {
    // SKEW order: A-W, B-W, B-B, A-B.
    let g = play(&Game::start_with(SeatOrder::Skew), "e2e4"); // A-W moved, B-W to move
    let p = g.pass().expect("not in check");
    assert_eq!(p.seat_to_move(), (1, Color::Black));
    assert_eq!(p.boards[1].turn(), Color::Black);
    assert_eq!(p.hash(), p.hash_from_scratch());
    assert_ne!(p.hash(), g.hash());
    // B-Black passes too: board B is back as it was, only the phase moved on.
    let pp = p.pass().unwrap();
    assert_eq!(pp.seat_to_move(), (0, Color::Black));
    assert_eq!(pp.hash(), pp.hash_from_scratch());
    assert_eq!(pp.boards[1].board(), g.boards[1].board());
    // A-Black can move normally after the passes.
    let after = play(&pp, "e7e5");
    assert_eq!(after.seat_to_move(), (0, Color::White));
}

#[test]
fn pass_clears_pending_and_is_refused_in_check() {
    let g = Game::start_with(SeatOrder::Skew);
    let g = play(&g, "e2e4");
    let g = play(&g, "e2e4");
    let g = play(&g, "d7d5");
    let g = play(&g, "f7f6");
    let g = play(&g, "d1h5"); // A-W checks A-Black
    let g = play(&g, "e4d5"); // B-W captures: pending on B
    let p = g.pass().unwrap(); // B-Black declines to recapture
    assert_eq!(p.capture_pending, [false, false]);
    assert!(p.boards[0].is_check());
    assert!(p.pass().is_none(), "A-Black is in check and cannot pass");
}

fn best_and_score(g: &Game, depth: u32, opts: &str) -> (String, i32) {
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &evaluate };
    let tt = TranspositionTable::new(4);
    let r = search_with(g, depth, 1, &control, Options::parse(opts).unwrap(), &tt, |_| {});
    (r.best.unwrap().to_uci(CastlingMode::Standard).to_string(), r.score)
}

#[test]
fn pass_quiescence_sees_recapture_across_the_other_board() {
    // A-White can take a pawn on d5 with the queen, but e6 guards it. A-Black's recapture comes
    // only after both seats on board B have moved.
    let g = Game::from_fens("4k3/8/4p3/3p4/8/8/8/3QK3[] w - - 0 1", START).unwrap();
    let (mv, _) = best_and_score(&g, 1, "qpass");
    assert_ne!(mv, "d1d5", "the pass quiescence must see exd5");
    let (mv, _) = best_and_score(&g, 1, "qpass,qlite");
    assert_ne!(mv, "d1d5");
    // Classic stand-pat lets B-White stop before A-Black recaptures, so it grabs the pawn.
    let (mv, _) = best_and_score(&g, 1, "qsp");
    assert_eq!(mv, "d1d5");
}

#[test]
fn stand_pat_modes_find_mate_in_one() {
    let a = "6k1/5ppp/8/8/8/8/8/3R2K1 w - - 0 1";
    let g = Game::from_fens(a, START).unwrap();
    for opts in ["qsp", "qpass", "qpass,qlite", "qforced"] {
        let (mv, _) = best_and_score(&g, 3, opts);
        assert_eq!(mv, "d1d8", "{opts}");
    }
}

#[test]
fn qreply_answers_team1_moves_at_the_horizon() {
    // Same trap as above. At depth 1 and 2 the leaf comes before A-Black has moved, so classic
    // stand-pat never sees exd5; `qreply` makes board A's next seat move before anyone stands pat.
    // A SKEW-order blind spot: in SYM A-Black moves at ply 2 and depth 2 sees exd5 in the main search.
    let g = Game::from_fens_with("4k3/8/4p3/3p4/8/8/8/3QK3[] w - - 0 1", START, SeatOrder::Skew).unwrap();
    for depth in [1, 2] {
        let (mv, _) = best_and_score(&g, depth, "qsp");
        assert_eq!(mv, "d1d5", "depth {depth}: stand-pat is blind to the recapture");
        let (mv, _) = best_and_score(&g, depth, "qreply");
        assert_ne!(mv, "d1d5", "depth {depth}: qreply must see exd5");
    }
    // SYM: A-Black replies at ply 2, so plain stand-pat at depth 2 already sees exd5.
    let g = Game::from_fens_with("4k3/8/4p3/3p4/8/8/8/3QK3[] w - - 0 1", START, SeatOrder::Sym).unwrap();
    let (mv, _) = best_and_score(&g, 2, "qsp");
    assert_ne!(mv, "d1d5", "SYM depth 2 must see exd5");
}
