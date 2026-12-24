//! Two-board bughouse engine. The turn order is fixed (default SYM: A-White, B-White, A-Black,
//! B-Black; see `game::SeatOrder`) or follows a time limit per move (`game::Timing::Delay`).
//!
//! Rules come from shakmaty's Crazyhouse. Captured pieces are handed to the partner's pocket on the
//! other board, as pychess does. Team 1 holds A-White and B-Black; team 2 holds B-White and A-Black.

pub mod clock;
pub mod eval;
pub mod game;
pub mod search;
pub mod session;
pub mod uci;
#[cfg(target_arch = "wasm32")]
pub mod web;
