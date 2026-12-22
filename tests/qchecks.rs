//! Drop-check tactics at the search horizon: positions where the win or the defence is a
//! check (usually a drop) just past the main search. Checks which option sets find them.

use bughouse_uci::eval::evaluate;
use bughouse_uci::game::{Game, SeatOrder};
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable};
use shakmaty::CastlingMode;
use std::sync::atomic::AtomicBool;

/// Quiet board B for positions where only board A matters.
const QUIET_B: &str = "4k3/pppp4/8/8/8/8/PPPP4/4K3 w - - 0 10";

struct Case {
    name: &'static str,
    fen_a: &'static str,
    fen_b: &'static str,
    depth: u32,
    /// Depth in the SKEW order. In SYM the defender (A-Black) moves one ply earlier when A-White
    /// is to move, so defences use depth - 1 there to keep the threat just past the main search.
    /// Attack: solved if the search reports a forced mate. Defence: solved if the chosen move
    /// does not lose to a mate that a deeper default search finds.
    attack: bool,
    /// Defence: the tempting move that loses. Any other move solves it, provided a depth-4 default
    /// search after it finds no mate against the mover.
    bait: &'static str,
}

const CASES: &[Case] = &[
    // Black threatens R@d1#. Rxa5 wins a knight but leaves the back rank.
    Case { name: "backrank-defence", fen_a: "6k1/5ppp/8/n7/8/8/5PPP/R5K1[r] w - - 0 10", fen_b: QUIET_B, depth: 3, attack: false, bait: "a1a5" },
    // Black threatens Q@h1# (Bb7 guards h1). Rxa5 wins a knight and loses.
    Case { name: "queen-drop-defence", fen_a: "6k1/1b3ppp/8/n7/8/6P1/5P1P/R5K1[q] w - - 0 10", fen_b: QUIET_B, depth: 3, attack: false, bait: "a1a5" },
    // Black threatens N@f2# (smothered). Rxa5 wins a knight and loses.
    Case { name: "knight-drop-defence", fen_a: "6k1/5ppp/8/n7/8/8/6PP/R5RK[n] w - - 0 10", fen_b: QUIET_B, depth: 3, attack: false, bait: "a1a5" },
    // Black threatens N@e2+ forking king and queen. Rxa5 wins a knight and loses the queen. Not a
    // mate, so the check needs `qevasion` as well: without it the checked king stands pat.
    Case { name: "fork-defence", fen_a: "6k1/5ppp/8/n7/3Q4/8/5PPP/R5K1[n] w - - 0 10", fen_b: QUIET_B, depth: 3, attack: false, bait: "a1a5" },
    // Q@g8+ Rxg8 N@f7# (Bc4 guards g8).
    Case { name: "smothered-attack", fen_a: "5r1k/6pp/8/8/2B5/8/5PPP/6K1[QN] w - - 0 10", fen_b: QUIET_B, depth: 4, attack: true, bait: "" },
    // N@g6+ hxg6 R@h3# (Ne7 guards g8). The black queen on a5 hangs as bait.
    Case { name: "rook-drop-attack", fen_a: "5r1k/4N1pp/8/q7/8/8/5PPP/R5K1[NR] w - - 0 10", fen_b: QUIET_B, depth: 4, attack: true, bait: "" },
    // The same for black, to move on board A: N@g3+ hxg3 R@h6#.
    Case { name: "rook-drop-attack-black", fen_a: "r5k1/5ppp/8/8/Q7/8/4n1PP/5R1K[nr] b - - 0 10", fen_b: "4k3/pppp4/8/8/8/8/PPPP4/4K3 w - - 0 11", depth: 4, attack: true, bait: "" },
];

const MATE_SCORE: i32 = 90_000;
/// The default before `qchecks` and `qevasion` were switched on.
const OFF: &str = "noqchecks,noqevasion";

/// Orders the cases are checked in: the default (SYM) and SKEW.
const ORDERS: [SeatOrder; 2] = [SeatOrder::Sym, SeatOrder::Skew];

fn game(case: &Case, order: SeatOrder) -> Game {
    // In SYM, A-Black to move means B-Black to move too (A-W, B-W, A-B, B-B): use a quiet board B
    // with Black to move so that A-Black moves first.
    let fen_b = if order == SeatOrder::Sym && case.fen_a.contains(" b ") {
        "4k3/pppp4/8/8/8/8/PPPP4/4K3 b - - 0 10"
    } else {
        case.fen_b
    };
    let g = Game::from_fens_with(case.fen_a, fen_b, order).unwrap();
    assert_eq!(g.seat_to_move().0, 0, "{}: board A moves first", case.name);
    g
}

fn depth(case: &Case, order: SeatOrder) -> u32 {
    if order == SeatOrder::Sym && !case.attack { case.depth - 1 } else { case.depth }
}

fn run(g: &Game, depth: u32, opts: &str) -> (shakmaty::Move, i32, u64) {
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &evaluate };
    let tt = TranspositionTable::new(4);
    let r = search_with(g, depth, 1, &control, Options::parse(opts).unwrap(), &tt, |_| {});
    (r.best.unwrap(), r.score, r.nodes)
}

fn best(case: &Case, order: SeatOrder, opts: &str) -> (String, i32, u64) {
    let g = game(case, order);
    let (m, s, n) = run(&g, depth(case, order), opts);
    (m.to_uci(CastlingMode::Standard).to_string(), s, n)
}

/// Whether `opts` at the case's depth solves it.
fn solves(case: &Case, order: SeatOrder, opts: &str) -> bool {
    let g = game(case, order);
    let mover_is_team1 = g.team_to_move() == 1;
    let (m, s, _) = run(&g, depth(case, order), opts);
    if case.attack {
        return if mover_is_team1 { s >= MATE_SCORE } else { s <= -MATE_SCORE };
    }
    // Defence: after the move, a depth-4 default search (the checked seat moves at its ply 2) must
    // not find a mate against the mover.
    let (_, after, _) = run(&g.push(m), 4, OFF);
    let after = if mover_is_team1 { after } else { -after };
    m.to_uci(CastlingMode::Standard).to_string() != case.bait && after > -MATE_SCORE
}

/// Which cases each option set solves at the case's depth. Run with
/// `cargo test --release --test qchecks -- --ignored --nocapture`.
#[test]
#[ignore]
fn survey() {
    for order in ORDERS {
        for c in CASES {
            for opts in [OFF, "noqchecks", "noqevasion", "default"] {
                let (m, s, n) = best(c, order, opts);
                let d = depth(c, order);
                println!("{order:?} {:22} {:18} d{d} {:8} {:8} {:8} {}", c.name, opts, m, s, n, solves(c, order, opts));
            }
            let (m, s, _) = best(&Case { depth: 8, ..*c }, order, OFF);
            println!("{order:?} {:22} {:18} d8 {:8} {:8}", c.name, "ref", m, s);
        }
    }
}


#[test]
fn old_default_misses_drop_checks_at_the_horizon() {
    // These document the gap `qchecks` closes; a stronger default may legitimately solve some.
    for order in ORDERS {
        for c in CASES {
            assert!(!solves(c, order, OFF), "{order:?} {}: the old default now solves it; update the test", c.name);
        }
    }
}

#[test]
fn default_qchecks_with_qevasion_solves_all() {
    for order in ORDERS {
        for c in CASES {
            assert!(solves(c, order, "default"), "{order:?} {}", c.name);
        }
    }
}

#[test]
fn qchecks_alone_sees_drop_mates_but_not_the_fork() {
    for order in ORDERS {
        for c in CASES {
            // Without `qevasion` the checked side stands pat, so only checks that mate count.
            assert_eq!(solves(c, order, "noqevasion"), c.name != "fork-defence", "{order:?} {}", c.name);
        }
    }
}

#[test]
fn selectivity_options_still_solve_all() {
    for opts in ["lmrgrade,lmp", "lmrgrade,lmp,checkorder", "lmrgrade,lmp,checkorder,checkext"] {
        for order in ORDERS {
            for c in CASES {
                assert!(solves(c, order, opts), "{opts} {order:?} {}", c.name);
            }
        }
    }
}

#[test]
/// Reverse futility (`rfp`) is left out: it misses rook-drop-attack-black under SKEW.
fn pruning_round2_options_still_solve_all() {
    for opts in [
        "futility",
        "futility,fut1=400,fut2=800",
        "futility,fut1=400,fut2=800,lmrdiv=200",
    ] {
        for order in ORDERS {
            for c in CASES {
                assert!(solves(c, order, opts), "{opts} {order:?} {}", c.name);
            }
        }
    }
}

#[test]
/// Same-team pair selectivity (`pair`, results/pair-selectivity.txt); a no-op under SKEW.
fn pair_options_still_solve_all() {
    for opts in ["pair", "pair,pairquiet"] {
        for order in ORDERS {
            for c in CASES {
                assert!(solves(c, order, opts), "{opts} {order:?} {}", c.name);
            }
        }
    }
}
