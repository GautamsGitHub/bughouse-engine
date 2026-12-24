//! Two-board game state and turn order (`Timing`): either a fixed cyclic seat order (`SeatOrder`)
//! or `Delay`, where a team on move on both boards may play its two moves in either order.

use shakmaty::{
    fen::Fen, variant::Crazyhouse, Bitboard, CastlingMode, Color, EnPassantMode, FromSetup, Move, Piece,
    Position, Role,
};

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1";
pub const MATE: i32 = 100_000;

/// The default ply order (SYM), indexed by phase: (board, colour) of the seat that moves.
/// A-White, B-White, A-Black, B-Black: the boards alternate, so every seat is answered by its
/// opponent two plies later with one move on the other board in between.
/// Code that knows the game's order should use `game.order.seats()`.
pub const SEATS: [(usize, Color); 4] = SeatOrder::DEFAULT.seats_const();

/// Fixed cyclic ply order of the four seats. White moves first on each board in every order.
/// SYM is the default: under SKEW team 1 scored about 18% in self-play, under SYM about 48%
/// (results/seatorder.txt).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SeatOrder {
    /// A-White, B-White, B-Black, A-Black (the default until 2026-12-21, then called CUR). Skewed: team 1's seats are answered by their
    /// opponent on the very next ply; team 2's seats after three plies (two moves on the other
    /// board), which gives team 2 a large advantage.
    Skew,
    /// A-White, B-White, A-Black, B-Black. Every seat is answered by its opponent two plies later,
    /// with exactly one move on the other board in between.
    #[default]
    Sym,
    /// A-White, A-Black, B-White, B-Black. Each team has one seat answered after one ply and one
    /// after three.
    Mix,
}

impl SeatOrder {
    pub const ALL: [SeatOrder; 3] = [SeatOrder::Skew, SeatOrder::Sym, SeatOrder::Mix];
    pub const DEFAULT: SeatOrder = SeatOrder::Sym;

    const fn seats_const(self) -> [(usize, Color); 4] {
        match self {
            SeatOrder::Skew => [(0, Color::White), (1, Color::White), (1, Color::Black), (0, Color::Black)],
            SeatOrder::Sym => [(0, Color::White), (1, Color::White), (0, Color::Black), (1, Color::Black)],
            SeatOrder::Mix => [(0, Color::White), (0, Color::Black), (1, Color::White), (1, Color::Black)],
        }
    }

    /// (board, colour) of the seat moving at each phase.
    #[inline]
    pub fn seats(self) -> &'static [(usize, Color); 4] {
        const SKEW: [(usize, Color); 4] = SeatOrder::Skew.seats_const();
        const SYM: [(usize, Color); 4] = SeatOrder::Sym.seats_const();
        const MIX: [(usize, Color); 4] = SeatOrder::Mix.seats_const();
        match self {
            SeatOrder::Skew => &SKEW,
            SeatOrder::Sym => &SYM,
            SeatOrder::Mix => &MIX,
        }
    }

    /// Phase index of a seat in this order.
    #[inline]
    pub fn index_of(self, board: usize, color: Color) -> usize {
        self.seats().iter().position(|&s| s == (board, color)).expect("every seat is in the order")
    }

    pub fn name(self) -> &'static str {
        match self {
            SeatOrder::Skew => "skew",
            SeatOrder::Sym => "sym",
            SeatOrder::Mix => "mix",
        }
    }

    /// Parses "skew" (or "cur"/"current", its name while it was the default), "sym" or "mix" (case-insensitive).
    pub fn parse(s: &str) -> Result<SeatOrder, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "skew" | "cur" | "current" => Ok(SeatOrder::Skew),
            "sym" => Ok(SeatOrder::Sym),
            "mix" => Ok(SeatOrder::Mix),
            other => Err(format!("unknown seat order {other:?} (skew, sym, mix)")),
        }
    }

    /// The order named by the BUGHOUSE_ORDER environment variable, else the default. For tools
    /// and match runners; the library itself never reads the environment.
    pub fn from_env() -> SeatOrder {
        match std::env::var("BUGHOUSE_ORDER") {
            Ok(s) if !s.trim().is_empty() => SeatOrder::parse(&s).expect("BUGHOUSE_ORDER"),
            _ => SeatOrder::default(),
        }
    }

    /// Phases consistent with both boards' sides to move: before phase q, a board whose seats
    /// have moved once in this cycle has Black to move, otherwise White.
    fn phases_matching(self, turns: [Color; 2]) -> impl Iterator<Item = u8> {
        let seats = *self.seats();
        (0..4u8).filter(move |&q| {
            (0..2).all(|b| {
                let moved = seats[..q as usize].iter().filter(|s| s.0 == b).count();
                let expect = if moved == 1 { Color::Black } else { Color::White };
                turns[b] == expect
            })
        })
    }
}

/// Who may move when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timing {
    /// The four seats move in a fixed cycle. Nobody can wait: checkmate ends the game at once.
    Ordered(SeatOrder),
    /// Each player has a fixed time per move, reset on every turn. The model: teams alternate
    /// turns, and a turn is one move on each board in either order. Phases, with whose turn it is
    /// on (A, B):
    ///
    /// | phase | turns | seat to move | team, half | next phase |
    /// |---|---|---|---|---|
    /// | 0 | W,W | A-White | 1, second | 1 |
    /// | 1 | B,W | B-White | 2, first | 2 (swap: A-Black moves first, 4) |
    /// | 2 | B,B | A-Black | 2, second | 3 |
    /// | 3 | W,B | B-Black | 1, first | 0 (swap: A-White moves first, 5) |
    /// | 4 | W,W | B-White | 2, second | 3 |
    /// | 5 | B,B | B-Black | 1, second | 1 |
    ///
    /// Phases 0-3 are exactly `sym`. The order inside a turn matters only if the first move
    /// captures a role the partner does not hold and the partner then drops it, so board B moves
    /// first unless a swap (see `swap_moves`) does that. A player with no legal move may wait for
    /// a piece from the partner, so a checkmate that a drop could block is not final at once.
    Delay,
}

impl Default for Timing {
    fn default() -> Self {
        Timing::Ordered(SeatOrder::DEFAULT)
    }
}

impl Timing {
    pub fn name(self) -> &'static str {
        match self {
            Timing::Ordered(order) => order.name(),
            Timing::Delay => "delay",
        }
    }

    /// Parses "delay" or a seat order (see `SeatOrder::parse`), case-insensitive.
    pub fn parse(s: &str) -> Result<Timing, String> {
        if s.trim().eq_ignore_ascii_case("delay") {
            return Ok(Timing::Delay);
        }
        SeatOrder::parse(s).map(Timing::Ordered).map_err(|_| format!("unknown timing {s:?} (sym, skew, mix, delay)"))
    }

    /// The timing named by the BUGHOUSE_ORDER environment variable, else the default. For tools
    /// and match runners; the library itself never reads the environment.
    pub fn from_env() -> Timing {
        match std::env::var("BUGHOUSE_ORDER") {
            Ok(s) if !s.trim().is_empty() => Timing::parse(&s).expect("BUGHOUSE_ORDER"),
            _ => Timing::default(),
        }
    }

    /// The seat order of phases 0-3. Under Delay it is `sym`.
    pub fn order(self) -> SeatOrder {
        match self {
            Timing::Ordered(order) => order,
            Timing::Delay => SeatOrder::Sym,
        }
    }
}

#[derive(Clone)]
pub struct Game {
    /// Board A (index 0) and board B (index 1).
    pub boards: [Crazyhouse; 2],
    /// Index into `order.seats()` of the seat to move. Under Delay also 4 and 5: see `Timing`.
    pub phase: u8,
    pub timing: Timing,
    /// The seat order of phases 0-3: `timing.order()`.
    pub order: SeatOrder,
    /// Delay, phases 4 and 5 after a swap: the seat to move may only drop this role. Its other
    /// moves give positions that the usual order (board B first) reaches too. Part of the hash.
    pub fed: Option<Role>,
    /// Delay: per board, whether its side to move has no legal move. Always false when Ordered.
    stuck: [bool; 2],
    /// None while running. Otherwise the outcome from team 1's point of view:
    /// +MATE (team 1 wins), -MATE (team 2 wins), or 0 (draw by stalemate).
    pub result: Option<i32>,
    /// Zobrist hash of each board on its own (pieces, promoted flags, pockets, turn, castling, ep).
    /// Kept up to date by `push`, which rehashes only the boards it changes.
    board_hash: [u64; 2],
    /// Per board: the last move played on it was a capture, so the opponent on that board has not
    /// yet had the chance to recapture. Quiescence uses this to decide when standing pat is safe.
    /// Not part of the hash.
    pub capture_pending: [bool; 2],
}

/// Zobrist keys, generated at compile time with splitmix64.
mod zobrist {
    const fn splitmix(state: u64) -> u64 {
        let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Number of distinct pocket counts with their own key. Larger counts share the last key.
    pub const POCKET_COUNTS: usize = 32;

    // Layout per board: pieces 2*6*64, promoted 64, pockets 2*5*POCKET_COUNTS, castling 64,
    // ep file 8, black to move 1. Then 6 phase keys and 6 `fed` keys (by role) after both boards.
    pub const PIECES: usize = 0;
    pub const PROMOTED: usize = PIECES + 2 * 6 * 64;
    pub const POCKETS: usize = PROMOTED + 64;
    pub const CASTLING: usize = POCKETS + 2 * 5 * POCKET_COUNTS;
    pub const EP: usize = CASTLING + 64;
    pub const TURN: usize = EP + 8;
    pub const PER_BOARD: usize = TURN + 1;
    pub const PHASE: usize = 2 * PER_BOARD;
    pub const FED: usize = PHASE + 6;
    pub const TOTAL: usize = FED + 6;

    pub static KEYS: [u64; TOTAL] = {
        let mut keys = [0u64; TOTAL];
        let mut i = 0;
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        while i < TOTAL {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            keys[i] = splitmix(state);
            i += 1;
        }
        keys
    };
}

/// Zobrist key for holding `n` of `piece` in a pocket of board `idx`; 0 for an empty slot, matching
/// `hash_board`, which hashes only non-zero counts.
fn pocket_key(idx: usize, piece: Piece, n: usize) -> u64 {
    use zobrist::*;
    if n == 0 {
        return 0;
    }
    let slot = (piece.color as usize * 5 + piece.role as usize - 1) * POCKET_COUNTS
        + n.min(POCKET_COUNTS - 1);
    KEYS[idx * PER_BOARD + POCKETS + slot]
}

/// Hash of one board's full state. `idx` selects the key set, so the same board on A and B hashes
/// differently.
pub fn hash_board(board: &Crazyhouse, idx: usize) -> u64 {
    use zobrist::*;
    let base = idx * PER_BOARD;
    let mut h = 0u64;
    let pieces = board.board();
    for color in Color::ALL {
        let ours = pieces.by_color(color);
        for role in Role::ALL {
            let offset = base + PIECES + (color as usize * 6 + role as usize - 1) * 64;
            for sq in ours & pieces.by_role(role) {
                h ^= KEYS[offset + sq as usize];
            }
        }
    }
    for sq in board.promoted() {
        h ^= KEYS[base + PROMOTED + sq as usize];
    }
    if let Some(pockets) = board.pockets() {
        for color in Color::ALL {
            for role in [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen] {
                let n = pockets[color][role] as usize;
                if n > 0 {
                    let slot = (color as usize * 5 + role as usize - 1) * POCKET_COUNTS
                        + n.min(POCKET_COUNTS - 1);
                    h ^= KEYS[base + POCKETS + slot];
                }
            }
        }
    }
    for sq in board.castles().castling_rights() {
        h ^= KEYS[base + CASTLING + sq as usize];
    }
    // Pseudo-legal rather than legal: much cheaper, and a superset of the state, so equal hashes
    // still mean equal positions. At worst a transposition is missed.
    if let Some(ep) = board.pseudo_legal_ep_square() {
        h ^= KEYS[base + EP + ep.file() as usize];
    }
    if board.turn() == Color::Black {
        h ^= KEYS[base + TURN];
    }
    h
}

/// `hash_board(old, idx) ^ hash_board(new, idx)`, computed from what differs between the two
/// boards. Cheaper than a full rehash after a move, which changes only a few squares.
fn hash_delta(old: &Crazyhouse, new: &Crazyhouse, idx: usize) -> u64 {
    use zobrist::*;
    let base = idx * PER_BOARD;
    let mut h = 0u64;
    let (ob, nb) = (old.board(), new.board());
    let changed = ob.occupied() ^ nb.occupied() | (ob.white() ^ nb.white());
    // Squares whose occupant may differ: occupancy or colour changed, or a piece was replaced.
    let mut roles_changed = changed;
    for role in Role::ALL {
        roles_changed |= ob.by_role(role) ^ nb.by_role(role);
    }
    for sq in roles_changed {
        if let Some(p) = ob.piece_at(sq) {
            h ^= KEYS[base + PIECES + (p.color as usize * 6 + p.role as usize - 1) * 64 + sq as usize];
        }
        if let Some(p) = nb.piece_at(sq) {
            h ^= KEYS[base + PIECES + (p.color as usize * 6 + p.role as usize - 1) * 64 + sq as usize];
        }
    }
    for sq in old.promoted() ^ new.promoted() {
        h ^= KEYS[base + PROMOTED + sq as usize];
    }
    if let (Some(op), Some(np)) = (old.pockets(), new.pockets()) {
        for color in Color::ALL {
            for role in [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen] {
                let (a, b) = (op[color][role] as usize, np[color][role] as usize);
                if a != b {
                    let piece = Piece { color, role };
                    h ^= pocket_key(idx, piece, a) ^ pocket_key(idx, piece, b);
                }
            }
        }
    }
    for sq in old.castles().castling_rights() ^ new.castles().castling_rights() {
        h ^= KEYS[base + CASTLING + sq as usize];
    }
    if let Some(ep) = old.pseudo_legal_ep_square() {
        h ^= KEYS[base + EP + ep.file() as usize];
    }
    if let Some(ep) = new.pseudo_legal_ep_square() {
        h ^= KEYS[base + EP + ep.file() as usize];
    }
    if old.turn() != new.turn() {
        h ^= KEYS[base + TURN];
    }
    h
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

    pub fn start_with(order: SeatOrder) -> Game {
        Game::start_timed(Timing::Ordered(order))
    }

    pub fn start_timed(timing: Timing) -> Game {
        Game::from_fens_timed(START_FEN, START_FEN, timing).expect("start FEN is valid")
    }

    /// `from_fens_timed` in the default order.
    pub fn from_fens(fen_a: &str, fen_b: &str) -> Result<Game, String> {
        Game::from_fens_timed(fen_a, fen_b, Timing::default())
    }

    pub fn from_fens_with(fen_a: &str, fen_b: &str, order: SeatOrder) -> Result<Game, String> {
        Game::from_fens_timed(fen_a, fen_b, Timing::Ordered(order))
    }

    /// The phase is read from both boards' move counters: total plies played so far, mod 4.
    /// Positions must come from a game that followed the order, or from start. If the counters do
    /// not fit (e.g. a position from a game played in another order), the phase is taken
    /// from the boards' sides to move instead: the first phase after the counted one that fits.
    ///
    /// Under Delay the sides to move alone give the phase, 0 to 3. If each team is on move on one
    /// board, `with_team_on_turn` selects the other team. As in `play_on`, only an unblockable
    /// mate sets `result`.
    pub fn from_fens_timed(fen_a: &str, fen_b: &str, timing: Timing) -> Result<Game, String> {
        let order = timing.order();
        let boards = [parse_board(fen_a)?, parse_board(fen_b)?];
        let counted = ((plies_on(&boards[0]) + plies_on(&boards[1])) % 4) as u8;
        let turns = [boards[0].turn(), boards[1].turn()];
        let fits: Vec<u8> = order.phases_matching(turns).collect();
        let phase = (0..4u8)
            .map(|k| (counted + k) % 4)
            .find(|q| fits.contains(q))
            .ok_or_else(|| format!("sides to move do not fit seat order {}", order.name()))?;
        let mut game = Game::from_parts_timed(boards, phase, None, timing);
        game.result = match timing {
            Timing::Ordered(_) => game.terminal_result_for(0).or_else(|| game.terminal_result_for(1)),
            Timing::Delay => game.final_mate(0).or_else(|| game.final_mate(1)),
        };
        Ok(game)
    }

    /// Builds a game from raw parts (no fixed-order or terminal checks) and computes its hash.
    /// Mainly for tests and tools that construct or transform positions directly. Default order.
    pub fn from_parts(boards: [Crazyhouse; 2], phase: u8, result: Option<i32>) -> Game {
        Game::from_parts_with(boards, phase, result, SeatOrder::default())
    }

    pub fn from_parts_with(boards: [Crazyhouse; 2], phase: u8, result: Option<i32>, order: SeatOrder) -> Game {
        Game::from_parts_timed(boards, phase, result, Timing::Ordered(order))
    }

    fn from_parts_timed(boards: [Crazyhouse; 2], phase: u8, result: Option<i32>, timing: Timing) -> Game {
        let board_hash = [hash_board(&boards[0], 0), hash_board(&boards[1], 1)];
        let stuck = match timing {
            Timing::Ordered(_) => [false; 2],
            Timing::Delay => [no_legal_move(&boards[0]), no_legal_move(&boards[1])],
        };
        Game {
            boards,
            phase,
            timing,
            order: timing.order(),
            fed: None,
            stuck,
            result,
            board_hash,
            capture_pending: [false; 2],
        }
    }

    /// Zobrist hash of the whole two-board state: both boards with their pockets, promoted flags,
    /// castling and en passant, plus the phase and `fed`. Move counters are not hashed.
    pub fn hash(&self) -> u64 {
        self.board_hash[0] ^ self.board_hash[1] ^ self.turn_key()
    }

    #[inline(always)]
    fn turn_key(&self) -> u64 {
        let phase = zobrist::KEYS[zobrist::PHASE + self.phase as usize];
        match self.fed {
            None => phase,
            Some(role) => phase ^ zobrist::KEYS[zobrist::FED + role as usize - 1],
        }
    }

    /// Zobrist hash of board `idx` alone (pieces, promoted flags, pockets, turn, castling, ep).
    #[inline(always)]
    pub fn board_hash(&self, idx: usize) -> u64 {
        self.board_hash[idx]
    }

    /// Hash recomputed from scratch, for checking the cached value.
    pub fn hash_from_scratch(&self) -> u64 {
        hash_board(&self.boards[0], 0) ^ hash_board(&self.boards[1], 1) ^ self.turn_key()
    }

    /// Index into `order.seats()` of the seat to move: the phase, except that phases 4 and 5 are
    /// the same seats as 1 and 3.
    #[inline(always)]
    pub fn seat_index(&self) -> usize {
        seat_of_phase(self.phase)
    }

    /// (board, colour) of the seat to move. Under Delay, at phases 1 and 3, the same team's seat
    /// on board A may move first instead: see `swap_moves`.
    pub fn seat_to_move(&self) -> (usize, Color) {
        self.order.seats()[self.seat_index()]
    }

    pub fn team_to_move(&self) -> u8 {
        let (board, color) = self.seat_to_move();
        team_of(board, color)
    }

    /// Team of the seat that moves after this one. Under SKEW it is always the other team; under
    /// the others a team sometimes moves twice in a row.
    pub fn next_team(&self) -> u8 {
        let (board, color) = self.order.seats()[seat_of_phase(next_phase(self.phase))];
        team_of(board, color)
    }

    /// Whether the seat to move is on the same team as the seat that moved before it.
    pub fn second_of_pair(&self) -> bool {
        self.phase >= 4 || {
            let (board, color) = self.order.seats()[(self.phase as usize + 3) % 4];
            team_of(board, color) == self.team_to_move()
        }
    }

    /// Plies until the seat (board, colour) is to move, 0 if it is now. Under Delay, assumes no
    /// swaps from here on.
    #[inline]
    pub fn plies_until(&self, board: usize, color: Color) -> u32 {
        let target = self.order.index_of(board, color);
        if self.phase < 4 {
            return ((target + 4 - self.phase as usize) % 4) as u32;
        }
        let (mut phase, mut plies) = (self.phase, 0);
        while seat_of_phase(phase) != target {
            phase = next_phase(phase);
            plies += 1;
        }
        plies
    }

    /// Legal moves of the seat to move. Swaps are not included: see `swap_moves`.
    pub fn legal_moves(&self) -> shakmaty::MoveList {
        if self.result.is_some() {
            return shakmaty::MoveList::new();
        }
        let (board, _) = self.seat_to_move();
        let Some(fed) = self.fed else {
            // Returned directly: copying the large list would be slow.
            return self.boards[board].legal_moves();
        };
        let mut moves = self.boards[board].legal_moves();
        moves.retain(|m| matches!(m, Move::Put { role, .. } if *role == fed));
        moves
    }

    /// Play a legal move for the side to move. Captures hand the piece to the partner's pocket on the
    /// other board. The returned game has its result set if the move ends the game: when Ordered, by
    /// mate or stalemate; under Delay, as soon as the seat to move next cannot be saved.
    pub fn push(&self, m: Move) -> Game {
        let (idx, _) = self.seat_to_move();
        let mut next = self.play_board(idx, m, next_phase(self.phase));
        next.result = match self.timing {
            Timing::Ordered(_) => next.terminal_result_for(idx),
            Timing::Delay => next.final_mate(idx).or_else(|| next.model_result()),
        };
        next
    }

    /// Delay, phase 1 or 3: board A's seat plays `m` before its partner on board B, who must then
    /// drop the role `m` captured (`fed`). For moves from `swap_moves`.
    pub fn push_swap(&self, m: Move) -> Game {
        debug_assert!(self.may_swap());
        let fed = captured_piece(&self.boards[0], m, self.boards[0].turn()).map(|(_, role)| role);
        let mut next = self.play_board(0, m, if self.phase == 1 { 4 } else { 5 });
        next.result = next.final_mate(0).or_else(|| next.model_result());
        if next.result.is_none() {
            next.fed = fed;
        }
        next
    }

    /// Plays `m` on board `idx` and moves on to `phase`. Leaves `result` and `fed` empty.
    #[inline(always)]
    fn play_board(&self, idx: usize, m: Move, phase: u8) -> Game {
        let mover_color = self.boards[idx].turn();
        let captured = captured_piece(&self.boards[idx], m, mover_color);

        let mut boards = self.boards.clone();
        let mut board_hash = self.board_hash;
        boards[idx].play_unchecked(m);
        if let Some((color, role)) = captured {
            // shakmaty's Crazyhouse also files the captured piece in the mover's own pocket on this
            // board. Bughouse sends it to the partner only, so undo that entry.
            boards[idx].pockets_mut()[Piece { color: mover_color, role }] -= 1;
            let partner = 1 - idx;
            let piece = Piece { color, role };
            if add_to_pocket(&mut boards[partner], piece) {
                // Only one pocket count changed: swap its key for the new count's.
                let n = usize::from(boards[partner].pockets().expect("crazyhouse")[piece]);
                board_hash[partner] ^= pocket_key(partner, piece, n - 1) ^ pocket_key(partner, piece, n);
            } else {
                board_hash[partner] = hash_board(&boards[partner], partner);
            }
        }
        board_hash[idx] ^= hash_delta(&self.boards[idx], &boards[idx], idx);

        let mut capture_pending = self.capture_pending;
        capture_pending[idx] = captured.is_some();
        let mut stuck = self.stuck;
        if self.timing == Timing::Delay {
            // Only the board moved on can become stuck, and only a new piece can free the other.
            stuck[idx] = no_legal_move(&boards[idx]);
            if stuck[1 - idx] && captured.is_some() {
                stuck[1 - idx] = no_legal_move(&boards[1 - idx]);
            }
        }
        Game {
            boards,
            phase,
            timing: self.timing,
            order: self.order,
            fed: None,
            stuck,
            result: None,
            board_hash,
            capture_pending,
        }
    }

    /// The seat to move passes: its board's turn flips and play moves on to the next seat. Not a
    /// legal bughouse move; quiescence uses it as "make some quiet move". None if the seat to move
    /// is in check (passing would leave its king capturable) or the game is over.
    pub fn pass(&self) -> Option<Game> {
        if self.result.is_some() {
            return None;
        }
        let (idx, _) = self.seat_to_move();
        if self.boards[idx].is_check() || self.stuck[idx] {
            return None;
        }
        let mut boards = self.boards.clone();
        let mut setup = boards[idx].to_setup(EnPassantMode::Legal);
        setup.swap_turn();
        boards[idx] = Crazyhouse::from_setup(setup, CastlingMode::Standard)
            .or_else(|e| e.ignore_too_much_material())
            .ok()?;
        let mut board_hash = self.board_hash;
        board_hash[idx] = hash_board(&boards[idx], idx);
        let mut capture_pending = self.capture_pending;
        capture_pending[idx] = false;
        let mut stuck = self.stuck;
        if self.timing == Timing::Delay {
            stuck[idx] = no_legal_move(&boards[idx]);
        }
        let mut next = Game {
            boards,
            phase: next_phase(self.phase),
            timing: self.timing,
            order: self.order,
            fed: None,
            stuck,
            result: None,
            board_hash,
            capture_pending,
        };
        if self.timing == Timing::Delay {
            next.result = next.model_result();
        }
        Some(next)
    }

    /// Ordered: result if the board that just moved has its side to move mated or stalemated.
    fn terminal_result_for(&self, idx: usize) -> Option<i32> {
        no_legal_move(&self.boards[idx]).then(|| self.stuck_score(idx))
    }

    /// What a side to move on board `idx` with no legal move gets if nothing frees it: a loss in
    /// check, else a draw.
    pub(crate) fn stuck_score(&self, idx: usize) -> i32 {
        let board = &self.boards[idx];
        match (board.is_check(), team_of(idx, board.turn())) {
            (false, _) => 0,
            (true, 1) => -MATE,
            (true, _) => MATE,
        }
    }

    // -----------------------------------------------------------------------------------------
    // Delay

    /// Colour and team on move on a board, from the board's own turn.
    pub fn pending(&self, board: usize) -> (Color, u8) {
        let color = self.boards[board].turn();
        (color, team_of(board, color))
    }

    /// Whether the side to move on `board` has no legal move, in check or not.
    pub fn is_stuck(&self, board: usize) -> bool {
        match self.timing {
            Timing::Ordered(_) => no_legal_move(&self.boards[board]),
            Timing::Delay => self.stuck[board],
        }
    }

    /// Real play under Delay: the side to move on `board` plays `m`, whatever the phase. None if
    /// that is illegal, the game is over or the timing is not Delay. If one team is then on move
    /// on both boards, it is its turn; if not, the mover's team is taken to move next (see
    /// `with_team_on_turn`). Only an unblockable mate sets `result`: a player with no legal move
    /// may wait for a piece, and the caller's clock ends that.
    pub fn play_on(&self, board: usize, m: Move) -> Option<Game> {
        if self.timing != Timing::Delay || self.result.is_some() || !self.boards[board].legal_moves().contains(&m) {
            return None;
        }
        let (_, team) = self.pending(board);
        let mut next = self.play_board(board, m, 0);
        next.phase = next.phase_for(team);
        next.result = next.final_mate(board);
        Some(next)
    }

    /// Delay, each team on move on one board: the same position with `team` moving next. None if
    /// one team is on move on both boards, or the timing is not Delay.
    pub fn with_team_on_turn(&self, team: u8) -> Option<Game> {
        if self.timing != Timing::Delay || self.pending(0).1 == self.pending(1).1 {
            return None;
        }
        let mut game = self.clone();
        game.phase = game.phase_for(team);
        game.fed = None;
        Some(game)
    }

    /// Plays `m` on `board` in a real game: `play_on` under Delay, and `push` when Ordered, if it
    /// is that board's turn. None if illegal.
    pub fn play_real(&self, board: usize, m: Move) -> Option<Game> {
        match self.timing {
            Timing::Delay => self.play_on(board, m),
            Timing::Ordered(_) => {
                (self.seat_to_move().0 == board && self.legal_moves().contains(&m)).then(|| self.push(m))
            }
        }
    }

    /// The Delay phase for the boards' turns. `team` moves next if both teams are on move.
    fn phase_for(&self, team: u8) -> u8 {
        match (self.boards[0].turn(), self.boards[1].turn(), team) {
            (Color::Black, Color::White, _) => 1,
            (Color::White, Color::Black, _) => 3,
            (Color::White, Color::White, 1) => 0,
            (Color::White, Color::White, _) => 4,
            (Color::Black, Color::Black, 1) => 5,
            (Color::Black, Color::Black, _) => 2,
        }
    }

    /// Delay: whether the seat on board A may move before its partner, who is to move.
    #[inline(always)]
    pub(crate) fn may_swap(&self) -> bool {
        self.timing == Timing::Delay && (self.phase == 1 || self.phase == 3)
    }

    /// Delay: the result if the side to move on `idx` is mated and no drop could ever help.
    fn final_mate(&self, idx: usize) -> Option<i32> {
        (self.stuck[idx] && unblockable(&self.boards[idx])).then(|| self.stuck_score(idx))
    }

    /// Delay: the result if the seat to move has no legal move and its partner cannot give it one
    /// before its turn is over. `push` and `pass` apply this. Positions from `play_on` do not have
    /// it applied, because there the player's clock may still be running.
    pub fn model_result(&self) -> Option<i32> {
        if self.result.is_some() || self.timing != Timing::Delay {
            return self.result;
        }
        let (idx, _) = self.seat_to_move();
        if !self.stuck[idx] || self.may_swap() && self.rescues().next().is_some() {
            return None;
        }
        // At phase 1 and 3 the partner may be stuck as well, and nobody can free it either.
        let partner = 1 - idx;
        if self.may_swap() && self.stuck[partner] && self.boards[partner].is_check() {
            return Some(self.stuck_score(partner));
        }
        Some(self.stuck_score(idx))
    }

    /// Delay, phase 1 or 3 with board B stuck: board A's moves that give B a legal move or are
    /// themselves an unblockable mate.
    fn rescues(&self) -> impl Iterator<Item = Move> + '_ {
        self.boards[0].legal_moves().into_iter().filter(|m| self.rescues_b(*m))
    }

    fn rescues_b(&self, m: Move) -> bool {
        let a = &self.boards[0];
        if captured_piece(a, m, a.turn()).is_some_and(|(_, role)| drop_squares(&self.boards[1], role).any()) {
            return true;
        }
        let mut after = a.clone();
        after.play_unchecked(m);
        after.is_check() && unblockable(&after) && after.legal_moves().is_empty()
    }

    /// Delay, phase 1 or 3: the moves board A's seat may play before its partner on board B, for
    /// `push_swap`. Normally the captures of a role the partner does not hold and could drop. If
    /// the partner has no legal move, only moves that rescue it or mate for good; and if it is
    /// not in check, one move that does neither, since waiting for the draw is a choice too.
    pub fn swap_moves(&self) -> shakmaty::MoveList {
        if !self.may_swap() || self.result.is_some() {
            return shakmaty::MoveList::new();
        }
        let [a, b] = &self.boards;
        if self.stuck[1] {
            let mut moves: shakmaty::MoveList = self.rescues().collect();
            if !b.is_check() {
                moves.extend(a.legal_moves().into_iter().find(|m| !self.rescues_b(*m)));
            }
            return moves;
        }
        let pocket = b.pockets().expect("crazyhouse")[b.turn()];
        let mut moves = a.capture_moves();
        moves.retain(|m| {
            captured_piece(a, *m, a.turn())
                .is_some_and(|(_, role)| pocket[role] == 0 && drop_squares(b, role).any())
        });
        moves
    }
}

/// Seat index of a phase: see `Game::seat_index`.
#[inline(always)]
fn seat_of_phase(phase: u8) -> usize {
    match phase {
        4 => 1,
        5 => 3,
        p => p as usize,
    }
}

/// The phase after a move by the seat to move (not a swap).
#[inline(always)]
fn next_phase(phase: u8) -> u8 {
    match phase {
        4 => 3,
        5 => 1,
        p => (p + 1) % 4,
    }
}

/// Whether the side to move has no legal move.
fn no_legal_move(board: &Crazyhouse) -> bool {
    // Out of check every drop onto an empty square is legal, so the first probe skips a full move
    // generation on most plies.
    if !board.is_check() && (has_legal_drop(board) || has_quick_legal_move(board)) {
        return false;
    }
    board.legal_moves().is_empty()
}

/// Squares where the side to move could legally drop a `role`, if it held one.
fn drop_squares(board: &Crazyhouse, role: Role) -> Bitboard {
    let checkers = board.checkers();
    let squares = if checkers.is_empty() {
        !board.board().occupied()
    } else {
        match (checkers.single_square(), board.board().king_of(board.turn())) {
            (Some(checker), Some(king)) => shakmaty::attacks::between(checker, king),
            _ => Bitboard::EMPTY,
        }
    };
    if role == Role::Pawn { squares & !Bitboard::BACKRANKS } else { squares }
}

/// Whether the side to move is in check and no drop could block it.
fn unblockable(board: &Crazyhouse) -> bool {
    board.is_check() && drop_squares(board, Role::Queen).is_empty()
}

/// True if the side to move holds a pocket piece that has an empty square to go to (pawns not on
/// the first or last rank). Only meaningful out of check, where any such drop is legal.
fn has_legal_drop(board: &Crazyhouse) -> bool {
    let Some(pockets) = board.pockets() else { return false };
    let mine = &pockets[board.turn()];
    let empty = !board.board().occupied();
    let pieces = mine.knight + mine.bishop + mine.rook + mine.queen;
    (pieces > 0 && empty.any())
        || (mine.pawn > 0 && (empty & !Bitboard::BACKRANKS).any())
}

/// True if the side to move, not in check, has a legal king step, knight move or single pawn push.
/// False means "not found here", not "no legal move". Cheap stand-in for a full move generation.
fn has_quick_legal_move(board: &Crazyhouse) -> bool {
    use shakmaty::attacks;
    let turn = board.turn();
    let b = board.board();
    let Some(king) = b.king_of(turn) else { return false };
    let us = b.by_color(turn);
    let occ = b.occupied();
    // King steps to squares the enemy does not attack once the king has left its square.
    for to in attacks::king_attacks(king) & !us {
        if b.attacks_to(to, !turn, occ ^ king).is_empty() {
            return true;
        }
    }
    // A piece is not pinned if the king stays safe with it removed. Out of check, any move of an
    // unpinned knight, or push of an unpinned pawn, then keeps the king safe.
    let unpinned = |sq: shakmaty::Square| b.attacks_to(king, !turn, occ ^ sq).is_empty();
    for sq in b.knights() & us {
        if (attacks::knight_attacks(sq) & !us).any() && unpinned(sq) {
            return true;
        }
    }
    let pawns = b.pawns() & us;
    let pushable = match turn {
        Color::White => pawns & !occ.shift(-8),
        Color::Black => pawns & !occ.shift(8),
    };
    for sq in pushable {
        if unpinned(sq) {
            return true;
        }
    }
    false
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

/// Adds one piece to a board's pockets. Edits the pocket in place, except when the board holds an
/// en passant square that is pseudo-legal but not legal: the old `to_setup`/`from_setup` round trip
/// dropped such a square, which changes the hash, so that rare case still rebuilds the board.
/// Returns true if only the pocket changed (false: the board was rebuilt and needs a full rehash).
fn add_to_pocket(board: &mut Crazyhouse, piece: Piece) -> bool {
    if board.pseudo_legal_ep_square().is_some() && board.legal_ep_square().is_none() {
        let mut setup = board.to_setup(EnPassantMode::Legal);
        let pockets = setup.pockets.get_or_insert_with(Default::default);
        pockets[piece] += 1;
        *board = Crazyhouse::from_setup(setup, CastlingMode::Standard)
            .or_else(|e| e.ignore_too_much_material())
            .expect("adding one pocket piece keeps a legal position");
        false
    } else {
        board.pockets_mut()[piece] += 1;
        true
    }
}
