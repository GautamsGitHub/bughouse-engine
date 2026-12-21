//! Symmetry tests for the evaluation. Team 1 = A-White + B-Black.
//!
//! - Colour-mirroring both boards turns team 1's pieces into team 2's: the score negates.
//! - Swapping the boards also turns team 1 into team 2: the score negates.
//! - Doing both maps every seat to its team-mate's seat two plies later in the SKEW order, so with
//!   the phase shifted by two the score is unchanged, including pocket waiting discounts.
//! - In any order, a team-swapping map that rotates the order is checked with waiting discounts.

use bughouse_uci::eval::{evaluate_material, evaluate_with, Weights};
use bughouse_uci::game::Game;
use shakmaty::{variant::Crazyhouse, CastlingMode, EnPassantMode, Position};

const POSITIONS: &str = include_str!("data/eval_positions.txt");

fn mirror(board: &Crazyhouse) -> Crazyhouse {
    board
        .to_setup(EnPassantMode::Legal)
        .into_mirrored()
        .position::<Crazyhouse>(CastlingMode::Standard)
        .or_else(|e| e.ignore_too_much_material())
        .expect("mirrored position is legal")
}

fn games() -> Vec<Game> {
    let mut out = Vec::new();
    for line in POSITIONS.lines().filter(|l| !l.trim().is_empty()) {
        let (a, b) = line.split_once('|').unwrap();
        let g = Game::from_fens(a.trim(), b.trim()).unwrap();
        // Every phase, so the waiting discount is exercised for every seat.
        for phase in 0..4 {
            out.push(Game::from_parts(g.boards.clone(), phase, g.result));
        }
    }
    assert!(out.len() >= 40);
    out
}

fn weight_sets() -> Vec<Weights> {
    let d = Weights::DEFAULT;
    vec![
        d,
        Weights::OFF,
        Weights { pocket_wait: 0, ..d },
        Weights { pocket_wait: 100, ..d },
        Weights { king_danger: 300, drop_threat: 300, ..d },
        Weights { phase_board: 100, ..d },
        Weights { drop_danger: 100, ..d },
        Weights { drop_danger: 250, drop_threat: 0, phase_board: 100, pocket_wait: 100, ..d },
        Weights { phase_board: 0, drop_danger: 0, ..d },
        Weights { safe_checks: 100, boxed_king: 100, pocket_bonus: 112, pocket_pawn: 0, ..d },
        Weights { safe_checks: 50, boxed_king: 150, drop_danger: 100, ..d },
    ]
}

#[test]
fn colour_mirror_negates_score() {
    for g in games() {
        let m = Game::from_parts([mirror(&g.boards[0]), mirror(&g.boards[1])], g.phase, g.result);
        for w in weight_sets() {
            // The fixed order is not colour-symmetric, so waiting discounts differ: switch them off.
            let w = Weights { pocket_wait: 0, ..w };
            assert_eq!(evaluate_with(&g, &w), -evaluate_with(&m, &w), "{w:?}");
        }
        assert_eq!(evaluate_material(&g), -evaluate_material(&m));
    }
}

#[test]
fn board_swap_negates_score() {
    for g in games() {
        let s = Game::from_parts([g.boards[1].clone(), g.boards[0].clone()], g.phase, g.result);
        for w in weight_sets() {
            let w = Weights { pocket_wait: 0, ..w };
            assert_eq!(evaluate_with(&g, &w), -evaluate_with(&s, &w), "{w:?}");
        }
        assert_eq!(evaluate_material(&g), -evaluate_material(&s));
    }
}

#[test]
fn board_swap_plus_mirror_keeps_score() {
    for g in games() {
        // SKEW: A-White, B-White, B-Black, A-Black. The map sends each seat two plies on.
        let skew = bughouse_uci::game::SeatOrder::Skew;
        let g = Game::from_parts_with(g.boards.clone(), g.phase, g.result, skew);
        let s = Game::from_parts_with([mirror(&g.boards[1]), mirror(&g.boards[0])], (g.phase + 2) % 4, None, skew);
        for w in weight_sets() {
            assert_eq!(evaluate_with(&g, &w), evaluate_with(&s, &w), "{w:?}");
        }
    }
}

/// In every order, a seat map that swaps the teams and turns the order into a rotation of itself
/// (by k phases) negates the score including waiting discounts, with the phase shifted by k.
#[test]
fn team_symmetry_in_every_order() {
    use bughouse_uci::game::{team_of, SeatOrder};
    use shakmaty::Color;
    type Map = fn(usize, Color) -> (usize, Color);
    let maps: [(Map, bool, bool); 3] = [
        (|b, c| (b, !c), false, true),     // colour mirror: teams swap
        (|b, c| (1 - b, c), true, false),  // board swap: teams swap
        (|b, c| (1 - b, !c), true, true),  // both: teams kept
    ];
    for order in SeatOrder::ALL {
        let seats = order.seats();
        for (map, swap, mir) in maps {
            let mapped: Vec<(usize, Color)> = seats.iter().map(|&(b, c)| map(b, c)).collect();
            let Some(k) = (0..4).find(|&k| (0..4).all(|i| seats[(i + k) % 4] == mapped[i])) else { continue };
            let negate = team_of(mapped[0].0, mapped[0].1) != team_of(seats[0].0, seats[0].1);
            for g in games() {
                let g = Game::from_parts_with(g.boards.clone(), g.phase, None, order);
                let f = |x: &shakmaty::variant::Crazyhouse| if mir { mirror(x) } else { x.clone() };
                let boards = if swap { [f(&g.boards[1]), f(&g.boards[0])] } else { [f(&g.boards[0]), f(&g.boards[1])] };
                let s = Game::from_parts_with(boards, ((g.phase as usize + k) % 4) as u8, None, order);
                for w in weight_sets() {
                    let (x, y) = (evaluate_with(&g, &w), evaluate_with(&s, &w));
                    assert_eq!(x, if negate { -y } else { y }, "{order:?} k {k} {w:?}");
                }
            }
        }
    }
}

#[test]
fn start_position_is_level() {
    let g = Game::start();
    for phase in 0..4 {
        let g = Game::from_parts(g.boards.clone(), phase, g.result);
        assert_eq!(evaluate_with(&g, &Weights::DEFAULT), 0);
    }
}

#[test]
fn off_weights_equal_material() {
    for g in games() {
        assert_eq!(evaluate_with(&g, &Weights::OFF), evaluate_material(&g));
    }
}
