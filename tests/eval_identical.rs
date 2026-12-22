//! The fast evaluation must return exactly what the old one did (reference copy in
//! tests/support/eval_reference.rs) on thousands of positions and several weight sets.
//! New weights that the reference does not know about must be at their neutral values here.

mod support {
    pub mod eval_reference;
    pub mod positions;
}

use bughouse_uci::eval::{evaluate_with, Weights};
use support::eval_reference::reference_evaluate_with;
use support::positions::random_positions;

fn weight_sets() -> Vec<Weights> {
    let d = Weights::DEFAULT;
    vec![
        d,
        Weights::OFF,
        Weights { pocket_wait: 100, ..d },
        Weights { pocket_wait: 37, pocket_pawn: 55, ..d },
        Weights { king_danger: 300, drop_threat: 300, mobility: 150, ..d },
        Weights { mobility: 33, centre: 77, structure: 13, passed: 41, shelter: 7, rook_files: 3, bishop_pair: 9, ..d },
        Weights { values: [100, 300, 300, 450, 800], ..d },
    ]
    .into_iter()
    // Terms added after the reference copy, at their neutral values.
    .map(|w| Weights { drop_danger: 0, phase_board: 0, safe_checks: 0, boxed_king: 0, pocket_bonus: 100, ..w })
    .collect()
}

#[test]
fn fast_eval_matches_reference() {
    let games = random_positions(6000, 0x5EED);
    let sets = weight_sets();
    let mut checked = 0;
    for g in &games {
        for w in &sets {
            assert_eq!(evaluate_with(g, w), reference_evaluate_with(g, w), "{w:?}");
            checked += 1;
        }
    }
    assert!(checked >= 40_000);
}

/// `evaluate` caches per-board terms by board hash; it must equal the uncached evaluation, also
/// on children of each position (one board unchanged, so cache hits) and on a second pass.
#[test]
fn cached_eval_matches_uncached() {
    use bughouse_uci::eval::evaluate;
    let games = random_positions(1500, 0xCAC4E);
    let mut hits_possible = 0;
    for pass in 0..2 {
        for g in &games {
            assert_eq!(evaluate(g), evaluate_with(g, &Weights::DEFAULT), "pass {pass}");
            if g.result.is_some() {
                continue;
            }
            for m in g.legal_moves() {
                let child = g.push(m);
                assert_eq!(evaluate(&child), evaluate_with(&child, &Weights::DEFAULT), "pass {pass}");
                hits_possible += 1;
            }
        }
    }
    assert!(hits_possible > 10_000);
}
