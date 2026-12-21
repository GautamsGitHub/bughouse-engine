use bughouse_uci::game::{Game, MATE};
use bughouse_uci::search::{search, Control};
use shakmaty::{uci::UciMove, CastlingMode, Color, Piece, Position, Role};
use std::sync::atomic::AtomicBool;

fn play(g: &Game, uci: &str) -> Game {
    let (idx, _) = g.seat_to_move();
    let m = UciMove::from_ascii(uci.as_bytes())
        .unwrap()
        .to_move(&g.boards[idx])
        .unwrap();
    assert!(g.legal_moves().contains(&m), "{uci} should be legal");
    g.push(m)
}

#[test]
fn fixed_order_cycles_seats() {
    // Default order SYM: A-White, B-White, A-Black, B-Black.
    let g = Game::start();
    assert_eq!(g.seat_to_move(), (0, Color::White)); // A-White
    let g = play(&g, "e2e4");
    assert_eq!(g.seat_to_move(), (1, Color::White)); // B-White
    let g = play(&g, "e2e4");
    assert_eq!(g.seat_to_move(), (0, Color::Black)); // A-Black
    let g = play(&g, "d7d5");
    assert_eq!(g.seat_to_move(), (1, Color::Black)); // B-Black
    let g = play(&g, "d7d5");
    assert_eq!(g.seat_to_move(), (0, Color::White)); // back to A-White
}

#[test]
fn cur_order_cycles_seats() {
    let g = Game::start_with(bughouse_uci::game::SeatOrder::Skew);
    assert_eq!(g.seat_to_move(), (0, Color::White)); // A-White
    let g = play(&g, "e2e4");
    assert_eq!(g.seat_to_move(), (1, Color::White)); // B-White
    let g = play(&g, "e2e4");
    assert_eq!(g.seat_to_move(), (1, Color::Black)); // B-Black
    let g = play(&g, "d7d5");
    assert_eq!(g.seat_to_move(), (0, Color::Black)); // A-Black
    let g = play(&g, "d7d5");
    assert_eq!(g.seat_to_move(), (0, Color::White)); // back to A-White
}

#[test]
fn capture_hands_piece_to_partner_on_other_board() {
    let g = Game::start();
    let g = play(&g, "e2e4"); // A-W
    let g = play(&g, "e2e4"); // B-W
    let g = play(&g, "d7d5"); // B-B
    let g = play(&g, "d7d5"); // A-B
    let g = play(&g, "e4d5"); // A-W captures the black pawn on A
    // The black pawn goes to board B's pocket, as pychess does.
    let pockets = g.boards[1].pockets().expect("crazyhouse pockets");
    assert_eq!(pockets[Piece { color: Color::Black, role: Role::Pawn }], 1);
    assert_eq!(pockets[Piece { color: Color::White, role: Role::Pawn }], 0);
    // The capturer's own board must not gain the piece.
    let own = g.boards[0].pockets().expect("crazyhouse pockets");
    assert_eq!(own[Piece { color: Color::White, role: Role::Pawn }], 0);
    assert_eq!(own[Piece { color: Color::Black, role: Role::Pawn }], 0);
}

#[test]
fn finds_mate_in_one_on_one_board() {
    // Board A: Rd8 mates (back rank). Board B: normal start.
    let a = "6k1/5ppp/8/8/8/8/8/3R2K1 w - - 0 1";
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
    let g = Game::from_fens(a, start).unwrap();
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &bughouse_uci::eval::evaluate };
    let res = search(&g, 2, 1, &control, |_| {});
    assert_eq!(res.best.map(|m| m.to_uci(CastlingMode::Standard).to_string()).as_deref(), Some("d1d8"));
    assert!(res.score >= MATE - 10, "score {} should be mate", res.score);
}

#[test]
fn checkmate_ends_game_for_mated_team() {
    let a = "6k1/5ppp/8/8/8/8/8/3R2K1 w - - 0 1";
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
    let g = Game::from_fens(a, start).unwrap();
    let g = play(&g, "d1d8");
    // Board A's side to move (Black, team 2) is mated: team 1 wins.
    assert_eq!(g.result, Some(MATE));
}

#[test]
fn start_position_is_balanced() {
    use bughouse_uci::eval::evaluate;
    assert_eq!(evaluate(&Game::start()), 0);
}
