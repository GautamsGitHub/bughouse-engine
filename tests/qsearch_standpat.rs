//! Documents a search issue found while measuring the evaluation (search.rs is owned elsewhere).
//!
//! The engine's quiescence has no stand-pat: whenever the side to move has a capture it must make
//! one, even a losing one. Here board B's White queen on h5 can only capture defended pawns
//! (Qxf7+ Kxf7, Qxh7 Rxh7). After any A-White move at depth 1, the leaf has B-White to move, so
//! quiescence forces team 2 to throw the queen away and the root score is +1600 for team 1
//! in a level position. Ignored until the search is fixed; run with `--ignored`.

use std::sync::atomic::AtomicBool;

use bughouse_uci::eval::evaluate_material;
use bughouse_uci::game::{Game, START_FEN};
use bughouse_uci::search::{search, Control};
use shakmaty::{fen::Fen, variant::Crazyhouse, CastlingMode};

fn board(fen: &str) -> Crazyhouse {
    Fen::from_ascii(fen.as_bytes()).unwrap().into_position(CastlingMode::Standard).unwrap()
}

#[test]
#[ignore = "search.rs quiescence has no stand-pat"]
fn quiescence_does_not_force_losing_captures() {
    let game = Game {
        boards: [
            board(START_FEN),
            board("rnbqkbnr/ppp2ppp/3p4/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR[] w KQkq - 0 1"),
        ],
        phase: 0,
        result: None,
    };
    assert_eq!(evaluate_material(&game), 0);
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &evaluate_material };
    let res = search(&game, 1, 1, &control, |_| {});
    assert!(res.score.abs() < 300, "level position scored {}", res.score);
}
