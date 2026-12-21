use bughouse_uci::game::{Game, SeatOrder};
use shakmaty::{uci::UciMove, Position};

fn play(g: &Game, uci: &str) -> Game {
    let (idx, _) = g.seat_to_move();
    let m = UciMove::from_ascii(uci.as_bytes())
        .unwrap()
        .to_move(&g.boards[idx])
        .unwrap();
    assert!(g.legal_moves().contains(&m), "{uci} should be legal");
    let next = g.push(m);
    assert_eq!(next.hash(), next.hash_from_scratch(), "cached hash after {uci}");
    next
}

fn play_all(mut g: Game, moves: &[&str]) -> Game {
    for m in moves {
        g = play(&g, m);
    }
    g
}

#[test]
fn transposed_move_orders_hash_equal() {
    // Swap the order of knight moves on both boards (valid in SKEW and SYM alike).
    let a = play_all(
        Game::start(),
        &["g1f3", "g1f3", "g8f6", "g8f6", "b1c3", "b1c3", "b8c6", "b8c6"],
    );
    let b = play_all(
        Game::start(),
        &["b1c3", "b1c3", "b8c6", "b8c6", "g1f3", "g1f3", "g8f6", "g8f6"],
    );
    assert_eq!(a.hash(), b.hash());
    // Different board FEN move counters are not part of the hash, but here they agree anyway.
    assert_ne!(a.hash(), Game::start().hash());
}

#[test]
fn transposition_with_captures_across_boards() {
    // Both lines trade pawns on board A (handing pawns to board B pockets) in different orders.
    // The move lists follow the SKEW order (A-W, B-W, B-B, A-B).
    let a = play_all(
        Game::start_with(SeatOrder::Skew),
        &["e2e4", "e2e4", "e7e5", "d7d5", "e4d5", "g1f3", "b8c6", "d8d5"],
    );
    let b = play_all(
        Game::start_with(SeatOrder::Skew),
        &["e2e4", "g1f3", "e7e5", "d7d5", "e4d5", "e2e4", "b8c6", "d8d5"],
    );
    assert_eq!(
        a.boards[1].pockets(),
        b.boards[1].pockets(),
        "test setup: same pockets"
    );
    assert_eq!(a.hash(), b.hash());
}

#[test]
fn pocket_only_difference_changes_hash() {
    let base = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
    let with_pawn = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[P] w KQkq - 0 1";
    let with_black_pawn = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[p] w KQkq - 0 1";
    let with_two = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[PP] w KQkq - 0 1";
    let g0 = Game::from_fens(base, base).unwrap();
    let hashes = [
        g0.hash(),
        Game::from_fens(with_pawn, base).unwrap().hash(),
        Game::from_fens(base, with_pawn).unwrap().hash(),
        Game::from_fens(with_black_pawn, base).unwrap().hash(),
        Game::from_fens(with_two, base).unwrap().hash(),
    ];
    for i in 0..hashes.len() {
        for j in i + 1..hashes.len() {
            assert_ne!(hashes[i], hashes[j], "positions {i} and {j} collide");
        }
    }
}

#[test]
fn phase_and_castling_change_hash() {
    // Same boards, different castling rights.
    let base = "r3k2r/8/8/8/8/8/8/R3K2R[] w KQkq - 0 1";
    let no_castle = "r3k2r/8/8/8/8/8/8/R3K2R[] w Kkq - 0 1";
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
    assert_ne!(
        Game::from_fens(base, start).unwrap().hash(),
        Game::from_fens(no_castle, start).unwrap().hash()
    );
    // Capture on A gives a piece to the partner on B; hash must change on B's side too.
    let g = play_all(Game::start(), &["e2e4", "e2e4", "d7d5", "d7d5"]);
    let after = play(&g, "e4d5");
    assert_ne!(g.hash(), after.hash());
    assert_eq!(after.hash(), after.hash_from_scratch());
}

#[test]
fn random_playouts_keep_cached_hash_and_no_collisions() {
    use shakmaty::{fen::Fen, EnPassantMode};
    use std::collections::HashMap;
    let mut seen: HashMap<u64, String> = HashMap::new();
    let mut state = 12345u64;
    let mut rnd = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    for _ in 0..200 {
        let mut g = Game::start();
        for _ in 0..80 {
            let moves = g.legal_moves();
            if moves.is_empty() {
                break;
            }
            g = g.push(moves[rnd() % moves.len()].clone());
            assert_eq!(g.hash(), g.hash_from_scratch());
            // The state without move counters.
            let key: Vec<String> = g
                .boards
                .iter()
                .map(|b| {
                    let f = Fen::from_position(b, EnPassantMode::Legal).to_string();
                    f.rsplitn(3, ' ').nth(2).unwrap().to_string()
                })
                .collect();
            let key = format!("{} | {} | {}", key[0], key[1], g.phase);
            if let Some(prev) = seen.insert(g.hash(), key.clone()) {
                assert_eq!(prev, key, "hash collision");
            }
        }
    }
}

#[test]
fn cached_hash_matches_scratch_in_random_games() {
    // Deterministic random playouts: push updates the hash incrementally, so check it after
    // every move against a full rehash.
    let mut state = 0x1234_5678_9abc_def0_u64;
    for _ in 0..200 {
        let mut g = Game::start();
        for _ in 0..300 {
            let moves = g.legal_moves();
            if moves.is_empty() {
                break;
            }
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let m = moves[(state >> 33) as usize % moves.len()];
            g = g.push(m);
            assert_eq!(g.hash(), g.hash_from_scratch());
        }
    }
}
