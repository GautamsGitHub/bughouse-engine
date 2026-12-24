//! Two-board bughouse engine in a fixed ply order (default SYM: A-White, B-White, A-Black,
//! B-Black; see `game::SeatOrder`).
//!
//! Rules come from shakmaty's Crazyhouse. Captured pieces are handed to the partner's pocket on the
//! other board, as pychess does. Team 1 holds A-White and B-Black; team 2 holds B-White and A-Black.

pub mod clock;
pub mod eval;
pub mod game;
pub mod search;
pub mod uci;
