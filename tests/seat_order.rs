//! Every seat order (SKEW, SYM, MIX): legal play follows the order, the incremental hash matches a
//! full rehash, and the search's team minimax stays exact when one team moves twice in a row.

use bughouse_uci::eval::evaluate_material;
use bughouse_uci::game::{Game, SeatOrder, MATE, START_FEN};
use bughouse_uci::search::{search_with, Control, Options, TranspositionTable};
use shakmaty::{fen::Fen, Color, EnPassantMode, Position};
use std::sync::atomic::AtomicBool;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn fens(g: &Game) -> (String, String) {
    (
        Fen::from_position(&g.boards[0], EnPassantMode::Legal).to_string(),
        Fen::from_position(&g.boards[1], EnPassantMode::Legal).to_string(),
    )
}

#[test]
fn orders_are_permutations_with_white_first() {
    for order in SeatOrder::ALL {
        let seats = order.seats();
        assert_eq!(seats[0], (0, Color::White), "{order:?}");
        for b in 0..2 {
            let w = order.index_of(b, Color::White);
            let bl = order.index_of(b, Color::Black);
            assert!(w < bl, "{order:?}: white moves first on board {b}");
        }
        assert_eq!(SeatOrder::parse(order.name()).unwrap(), order);
    }
    assert_eq!(SeatOrder::default().seats(), &bughouse_uci::game::SEATS);
    assert_eq!(SeatOrder::default(), SeatOrder::DEFAULT);
}

#[test]
fn random_playouts_follow_order_and_hash() {
    for order in SeatOrder::ALL {
        let mut rng = Lcg(17 + order as u64);
        for _ in 0..40 {
            let mut g = Game::start_with(order);
            for ply in 0..120 {
                if g.result.is_some() {
                    break;
                }
                assert_eq!(g.phase as usize, ply % 4);
                let (b, c) = g.seat_to_move();
                assert_eq!((b, c), order.seats()[ply % 4]);
                assert_eq!(g.boards[b].turn(), c, "{order:?} ply {ply}");
                assert_eq!(g.hash(), g.hash_from_scratch(), "{order:?} ply {ply}");
                // The FEN pair alone recovers the phase in the same order.
                let (fa, fb) = fens(&g);
                let back = Game::from_fens_with(&fa, &fb, order).unwrap();
                assert_eq!(back.phase, g.phase, "{order:?} ply {ply}");
                assert_eq!(back.hash(), g.hash());
                let moves = g.legal_moves();
                if moves.is_empty() {
                    break;
                }
                if ply % 7 == 3 {
                    if let Some(p) = g.pass() {
                        assert_eq!(p.hash(), p.hash_from_scratch());
                        assert_eq!(p.order, order);
                    }
                }
                let m = moves[rng.next() as usize % moves.len()].clone();
                g = g.push(m);
                assert_eq!(g.order, order);
            }
            assert_eq!(g.hash(), g.hash_from_scratch());
        }
    }
}

#[test]
fn cur_positions_load_in_every_order() {
    // Openings are written by SKEW games; other orders take the phase from the sides to move.
    let text = std::fs::read_to_string("openings/balanced1000.txt").unwrap();
    for line in text.lines().take(200) {
        let (a, b) = line.split_once('|').unwrap();
        let skew = Game::from_fens_with(a.trim(), b.trim(), SeatOrder::Skew).unwrap();
        for order in SeatOrder::ALL {
            let both_black = skew.boards.iter().all(|x| x.turn() == Color::Black);
            if order == SeatOrder::Mix && both_black {
                // MIX never has both Blacks to move (A-White, A-Black, B-White, B-Black).
                assert!(Game::from_fens_with(a.trim(), b.trim(), order).is_err());
                continue;
            }
            let g = Game::from_fens_with(a.trim(), b.trim(), order).unwrap();
            let (idx, c) = g.seat_to_move();
            assert_eq!(g.boards[idx].turn(), c);
            if order == SeatOrder::Skew {
                assert_eq!(g.phase, skew.phase);
            }
        }
    }
    // The start position is phase 0 in every order.
    for order in SeatOrder::ALL {
        assert_eq!(Game::from_fens_with(START_FEN, START_FEN, order).unwrap().phase, 0);
    }
}

const POSITIONS: [&str; 3] = [
    "rnbqkbnr/1pp1pp1p/p7/3p2p1/5PP1/3PP2B/PPPB3P/RN1QK1NR[] b KQkq - 1 6 | r2qkbnr/p1pbpppp/1p3n2/3p4/2B1P3/2P2N2/PP1P1PPP/RNBQK2R[] w KQkq - 5 6",
    "r1b1kb1r/pppqpp1p/2n2P1n/3p4/QP4p1/2P3PP/P2PPP2/RNB1KBNR[] b KQkq - 1 8 | r1bqkbnr/p1ppp3/1p3p1p/8/1nP1P1p1/2N3P1/P2P1P1P/R1BQKBNR[p] w KQkq - 0 8",
    "rnbqkbnr/1p3ppp/2pp4/p1p4q/8/1P2p3/P1PNPPPP/R1BK1BNR[] w kq - 2 9 | 1nbqkbnr/1r1pp1pp/1p2Np2/p1pPQ3/P2P4/8/RPP1PPPP/1NBQKB1R[] w Kk - 1 9",
];

fn score(g: &Game, depth: u32, threads: usize, opts: Options) -> i32 {
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &evaluate_material };
    let tt = TranspositionTable::new(4);
    search_with(g, depth, threads, &control, opts, &tt, |_| {}).score
}

/// Brute-force team minimax with no pruning down to the last ply, whose value is a depth-1
/// search (each move followed by quiescence, which no main-search pruning can affect).
fn brute(g: &Game, depth: u32) -> i32 {
    if let Some(r) = g.result {
        // Not expected in these positions at this depth.
        panic!("terminal {r} inside brute-force tree");
    }
    if depth == 1 {
        return score(g, 1, 1, Options::plain());
    }
    let max = g.team_to_move() == 1;
    let vals = g.legal_moves().into_iter().map(|m| brute(&g.push(m), depth - 1));
    if max { vals.max().unwrap() } else { vals.min().unwrap() }
}

fn assert_not_mate(s: i32) {
    assert!(s.abs() < MATE - 1000, "unexpected mate score {s}");
}

#[test]
fn same_team_twice_matches_brute_force_minimax() {
    for order in [SeatOrder::Sym, SeatOrder::Mix] {
        for line in POSITIONS {
            let (a, b) = line.split_once('|').unwrap();
            let g = Game::from_fens_with(a.trim(), b.trim(), order).unwrap();
            let want = brute(&g, 3);
            assert_not_mate(want);
            let plain = score(&g, 3, 1, Options::plain());
            let full = score(&g, 3, 1, Options::parse("nolmr").unwrap());
            let threads = score(&g, 3, 3, Options::parse("nolmr").unwrap());
            assert_eq!(plain, want, "{order:?} plain d3 {line}");
            assert_eq!(full, want, "{order:?} pvs+tt d3 {line}");
            assert_eq!(threads, want, "{order:?} 3 threads d3 {line}");
        }
    }
}

#[test]
fn heuristics_keep_fixed_depth_score_every_order() {
    for order in SeatOrder::ALL {
        for line in POSITIONS {
            let (a, b) = line.split_once('|').unwrap();
            let g = Game::from_fens_with(a.trim(), b.trim(), order).unwrap();
            for phase in 0..4u8 {
                // Every phase: each start point in the cycle, so every same-team pair is crossed.
                let (idx, c) = order.seats()[phase as usize];
                if g.boards[idx].turn() != c {
                    continue;
                }
                let g = Game::from_parts_with(g.boards.clone(), phase, None, order);
                let plain = score(&g, 4, 1, Options::plain());
                let full = score(&g, 4, 2, Options::parse("nolmr").unwrap());
                assert_eq!(plain, full, "{order:?} phase {phase} d4 {line}");
            }
        }
    }
}
