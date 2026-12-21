//! Iterative-deepening team minimax with alpha-beta and capture quiescence.
//!
//! Team 1 maximises and team 2 minimises. The fixed ply order puts consecutive plies on
//! opposite teams, so this is plain minimax over teams rather than negamax.
//!
//! Parallelism is at the root only: threads share one atomic bound and take root moves from a
//! shared counter. The best move and its score are shared under a mutex.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use shakmaty::{Move, MoveList};

use crate::game::{Game, MATE};

const INF: i32 = 1_000_000_000;
const MAX_PLY: i32 = 200;
const QUIESCENCE_PLIES: u32 = 4;

#[derive(Debug, Clone, Copy)]
pub struct Stopped;

/// Static evaluator: positive is good for team 1.
pub type Evaluator<'a> = &'a (dyn Fn(&Game) -> i32 + Sync);

/// Shared control for one `go`.
pub struct Control<'a> {
    pub stop: &'a AtomicBool,
    pub deadline: Option<Instant>,
    pub eval: Evaluator<'a>,
}

struct Ctx<'a> {
    nodes: u64,
    control: &'a Control<'a>,
}

impl Ctx<'_> {
    #[inline]
    fn tick(&mut self) -> Result<(), Stopped> {
        self.nodes += 1;
        if self.nodes & 1023 == 0 {
            if self.control.stop.load(Ordering::Relaxed) {
                return Err(Stopped);
            }
            if let Some(deadline) = self.control.deadline {
                if Instant::now() >= deadline {
                    return Err(Stopped);
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub best: Option<Move>,
    /// Team 1's point of view.
    pub score: i32,
    pub depth: u32,
    pub nodes: u64,
}

fn terminal_score(result: i32, ply: i32) -> i32 {
    if result > 0 {
        result - ply
    } else if result < 0 {
        result + ply
    } else {
        0
    }
}

/// Captures first, ordered by victim value. Drops last.
fn order(moves: &mut MoveList) {
    moves.sort_by_cached_key(|m| match m {
        Move::Normal { capture: Some(role), .. } => -victim_value(*role),
        Move::EnPassant { .. } => -1,
        Move::Put { .. } => 1,
        _ => 0,
    });
}

fn victim_value(role: shakmaty::Role) -> i32 {
    use shakmaty::Role::*;
    match role {
        Pawn => 100,
        Knight => 320,
        Bishop => 330,
        Rook => 500,
        Queen => 900,
        King => 0,
    }
}

fn is_capture(m: &Move) -> bool {
    matches!(m, Move::Normal { capture: Some(_), .. } | Move::EnPassant { .. })
}

fn alphabeta(
    game: &Game,
    depth: u32,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    ctx.tick()?;
    if let Some(result) = game.result {
        return Ok(terminal_score(result, ply));
    }
    if depth == 0 {
        return quiescence(game, alpha, beta, ply, 0, ctx);
    }
    let mut moves = game.legal_moves();
    if moves.is_empty() {
        return Ok((ctx.control.eval)(game));
    }
    order(&mut moves);

    let maximise = game.team_to_move() == 1;
    let mut best = if maximise { -INF } else { INF };
    for m in moves {
        let child = game.push(m);
        let score = alphabeta(&child, depth - 1, alpha, beta, ply + 1, ctx)?;
        if maximise {
            best = best.max(score);
            alpha = alpha.max(best);
        } else {
            best = best.min(score);
            beta = beta.min(best);
        }
        if alpha >= beta {
            break;
        }
    }
    Ok(best)
}

fn quiescence(
    game: &Game,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    qply: u32,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    ctx.tick()?;
    if let Some(result) = game.result {
        return Ok(terminal_score(result, ply));
    }
    // No pass in this model, so there is no stand-pat: search captures only, else evaluate.
    let mut captures: MoveList = game.legal_moves().into_iter().filter(is_capture).collect();
    if captures.is_empty() || qply >= QUIESCENCE_PLIES {
        return Ok((ctx.control.eval)(game));
    }
    order(&mut captures);

    let maximise = game.team_to_move() == 1;
    let mut best = if maximise { -INF } else { INF };
    for m in captures {
        let child = game.push(m);
        let score = quiescence(&child, alpha, beta, ply + 1, qply + 1, ctx)?;
        if maximise {
            best = best.max(score);
            alpha = alpha.max(best);
        } else {
            best = best.min(score);
            beta = beta.min(best);
        }
        if alpha >= beta {
            break;
        }
    }
    Ok(best)
}

/// Search the root to one fixed depth across `threads` workers. Returns Err if stopped part way,
/// in which case the caller keeps the previous depth's result.
fn search_depth(
    game: &Game,
    depth: u32,
    threads: usize,
    control: &Control,
    root_order: &[Move],
) -> Result<(Option<Move>, i32, u64), Stopped> {
    let maximise = game.team_to_move() == 1;
    let alpha = AtomicI32::new(-INF); // team 1 bound, raised as results arrive
    let beta = AtomicI32::new(INF); // team 2 bound, lowered as results arrive
    let next = AtomicUsize::new(0);
    let best = Mutex::new((if maximise { -INF } else { INF }, None::<Move>));
    let total_nodes = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);

    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut ctx = Ctx { nodes: 0, control };
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= root_order.len() || stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let m = root_order[i].clone();
                    let child = game.push(m.clone());
                    let (a, b) = (alpha.load(Ordering::Relaxed), beta.load(Ordering::Relaxed));
                    let score = match alphabeta(&child, depth - 1, a, b, 1, &mut ctx) {
                        Ok(s) => s,
                        Err(Stopped) => {
                            stopped.store(true, Ordering::Relaxed);
                            break;
                        }
                    };
                    let mut guard = best.lock().unwrap();
                    if maximise {
                        if score > guard.0 {
                            *guard = (score, Some(m));
                        }
                        alpha.fetch_max(guard.0, Ordering::Relaxed);
                    } else {
                        if score < guard.0 {
                            *guard = (score, Some(m));
                        }
                        beta.fetch_min(guard.0, Ordering::Relaxed);
                    }
                }
                total_nodes.fetch_add(ctx.nodes as usize, Ordering::Relaxed);
            });
        }
    });

    if stopped.load(Ordering::Relaxed) {
        return Err(Stopped);
    }
    let (score, best_move) = best.into_inner().unwrap();
    Ok((best_move, score, total_nodes.load(Ordering::Relaxed) as u64))
}

/// Iterative deepening up to `max_depth`. Stops early on stop, deadline or a forced mate.
pub fn search(
    game: &Game,
    max_depth: u32,
    threads: usize,
    control: &Control,
    mut on_depth: impl FnMut(&SearchResult),
) -> SearchResult {
    let mut best = SearchResult { best: None, score: 0, depth: 0, nodes: 0 };
    if game.result.is_some() {
        return best;
    }
    let mut root_moves = game.legal_moves();
    if root_moves.is_empty() {
        return best;
    }
    let threads = threads.max(1);
    let mut total_nodes = 0u64;

    for depth in 1..=max_depth {
        // Put the previous best move first at each new depth.
        order(&mut root_moves);
        if let Some(prev) = &best.best {
            if let Some(pos) = root_moves.iter().position(|m| m == prev) {
                root_moves[..=pos].rotate_right(1);
            }
        }
        match search_depth(game, depth, threads, control, &root_moves) {
            Ok((mv, score, nodes)) => {
                total_nodes += nodes;
                best = SearchResult {
                    best: mv,
                    score,
                    depth,
                    nodes: total_nodes,
                };
                on_depth(&best);
                if score.abs() >= MATE - MAX_PLY {
                    break;
                }
            }
            Err(Stopped) => break,
        }
    }
    best
}
