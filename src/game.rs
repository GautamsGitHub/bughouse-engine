//! Two-board game state. The side to move is read from the two boards, so the fixed order needs
//! no stored phase.

use shakmaty::{
    fen::Fen, variant::Crazyhouse, CastlingMode, Color, EnPassantMode, FromSetup, Move, Piece,
    Position, Role,
};

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
pub const MATE: i32 = 100_000;

/// Fixed ply order, indexed by phase: (board, colour) of the seat that moves.
/// A-White, B-White, B-Black, A-Black. Each board still alternates colours, but the boards
/// do not alternate, so a board's side to move does not identify the phase alone.
pub const SEATS: [(usize, Color); 4] = [
    (0, Color::White),
    (1, Color::White),
    (1, Color::Black),
    (0, Color::Black),
];

#[derive(Clone)]
pub struct Game {
    /// Board A (index 0) and board B (index 1).
    pub boards: [Crazyhouse; 2],
    /// Index into SEATS of the seat to move.
    pub phase: u8,
    /// None while running. Otherwise the outcome from team 1's point of view:
    /// +MATE (team 1 wins), -MATE (team 2 wins), or 0 (draw by stalemate).
    pub result: Option<i32>,
}

/// Plies already played on one board, from its FEN move counter and side to move.
fn plies_on(board: &Crazyhouse) -> u32 {
    let fullmoves = board.fullmoves().get();
    2 * (fullmoves - 1) + u32::from(board.turn() == Color::Black)
}

/// Team number for a seat: `board` 0 = A, 1 = B.
pub fn team_of(board: usize, color: Color) -> u8 {
    match (board, color) {
        (0, Color::White) | (1, Color::Black) => 1,
        _ => 2,
    }
}

fn parse_board(fen: &str) -> Result<Crazyhouse, String> {
    Fen::from_ascii(fen.as_bytes())
        .map_err(|e| format!("invalid FEN {fen:?}: {e}"))?
        .into_position::<Crazyhouse>(CastlingMode::Standard)
        .or_else(|e| e.ignore_too_much_material())
        .map_err(|_| format!("illegal position {fen:?}"))
}

impl Game {
    pub fn start() -> Game {
        Game::from_fens(START_FEN, START_FEN).expect("start FEN is valid")
    }

    /// The phase is read from both boards' move counters: total plies played so far, mod 4.
    /// Positions must come from a game that followed the fixed order, or from start.
    pub fn from_fens(fen_a: &str, fen_b: &str) -> Result<Game, String> {
        let boards = [parse_board(fen_a)?, parse_board(fen_b)?];
        let phase = ((plies_on(&boards[0]) + plies_on(&boards[1])) % 4) as u8;
        let (idx, colour) = SEATS[phase as usize];
        if boards[idx].turn() != colour {
            return Err(format!(
                "FEN move counters do not match the fixed order: board {} should have {colour:?} to move",
                if idx == 0 { "a" } else { "b" }
            ));
        }
        let mut game = Game { boards, phase, result: None };
        game.result = game.terminal_result_for(0).or_else(|| game.terminal_result_for(1));
        Ok(game)
    }

    /// (board, colour) of the seat to move.
    pub fn seat_to_move(&self) -> (usize, Color) {
        SEATS[self.phase as usize]
    }

    pub fn team_to_move(&self) -> u8 {
        let (board, color) = self.seat_to_move();
        team_of(board, color)
    }

    pub fn legal_moves(&self) -> shakmaty::MoveList {
        if self.result.is_some() {
            return shakmaty::MoveList::new();
        }
        let (board, _) = self.seat_to_move();
        self.boards[board].legal_moves()
    }

    /// Play a legal move for the side to move. Captures hand the piece to the partner's pocket on the
    /// other board. The returned game has its result set if the move mates or stalemates a board.
    pub fn push(&self, m: Move) -> Game {
        let (idx, _) = self.seat_to_move();
        let mover_color = self.boards[idx].turn();
        let captured = captured_piece(&self.boards[idx], m, mover_color);

        let mut boards = self.boards.clone();
        boards[idx].play_unchecked(m);
        if let Some((color, role)) = captured {
            // shakmaty's Crazyhouse also files the captured piece in the mover's own pocket on this
            // board. Bughouse sends it to the partner only, so undo that entry.
            boards[idx] = remove_from_pocket(&boards[idx], Piece { color: mover_color, role });
            let partner = 1 - idx;
            boards[partner] = add_to_pocket(&boards[partner], Piece { color, role });
        }

        let mut next = Game { boards, phase: (self.phase + 1) % 4, result: None };
        next.result = next.terminal_result_for(idx);
        next
    }

    /// Result if the board that just moved has its side to move mated or stalemated.
    fn terminal_result_for(&self, idx: usize) -> Option<i32> {
        let board = &self.boards[idx];
        if !board.legal_moves().is_empty() {
            return None;
        }
        if board.is_check() {
            let team = team_of(idx, board.turn());
            Some(if team == 1 { -MATE } else { MATE })
        } else {
            Some(0)
        }
    }
}

/// Piece handed to the partner, or None if the move captures nothing. The captured piece keeps its
/// own colour, matching pychess's pocket letters. A captured promoted piece reverts to a pawn.
fn captured_piece(board: &Crazyhouse, m: Move, mover_color: Color) -> Option<(Color, Role)> {
    let captured_color = !mover_color;
    match m {
        Move::Normal { capture: Some(role), to, .. } => {
            let role = if board.promoted().contains(to) { Role::Pawn } else { role };
            Some((captured_color, role))
        }
        Move::EnPassant { .. } => Some((captured_color, Role::Pawn)),
        _ => None,
    }
}

fn remove_from_pocket(board: &Crazyhouse, piece: Piece) -> Crazyhouse {
    let mut setup = board.to_setup(EnPassantMode::Legal);
    let pockets = setup.pockets.get_or_insert_with(Default::default);
    pockets[piece] -= 1;
    Crazyhouse::from_setup(setup, CastlingMode::Standard)
        .or_else(|e| e.ignore_too_much_material())
        .expect("removing a pocket piece keeps a legal position")
}

fn add_to_pocket(board: &Crazyhouse, piece: Piece) -> Crazyhouse {
    let mut setup = board.to_setup(EnPassantMode::Legal);
    let pockets = setup.pockets.get_or_insert_with(Default::default);
    pockets[piece] += 1;
    Crazyhouse::from_setup(setup, CastlingMode::Standard)
        .or_else(|e| e.ignore_too_much_material())
        .expect("adding one pocket piece keeps a legal position")
}
