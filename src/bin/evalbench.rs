//! Evaluation speed, and a check that it matches the reference copy of the old evaluation.
//!
//! usage: evalbench [positions] [rounds]
//!
//! Times `evaluate_with(DEFAULT)` and the reference `evaluate_with` from before the speed rewrite
//! on the same random playout positions, and counts positions where they differ under several
//! weight sets.

#[path = "../../tests/support/eval_reference.rs"]
mod eval_reference;
#[path = "../../tests/support/positions.rs"]
mod positions;

use std::hint::black_box;
use std::time::Instant;

use bughouse_uci::eval::{evaluate, evaluate_with, Weights};
use bughouse_uci::game::Game;

fn time(name: &str, games: &[Game], rounds: usize, f: &dyn Fn(&Game) -> i32) -> f64 {
    // One warm-up pass, then the best of `rounds` passes.
    let mut best = f64::INFINITY;
    for _ in 0..rounds + 1 {
        let t = Instant::now();
        let mut acc = 0i64;
        for g in games {
            acc += f(black_box(g)) as i64;
        }
        black_box(acc);
        best = best.min(t.elapsed().as_secs_f64() * 1e9 / games.len() as f64);
    }
    println!("{name:<12} {best:>7.1} ns/call");
    best
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).map_or(20_000, |a| a.parse().unwrap());
    let rounds: usize = args.get(2).map_or(5, |a| a.parse().unwrap());
    let games = positions::random_positions(n, 0xB0C4);
    println!("{} positions", games.len());

    // Terms added after the reference copy stay at their neutral values.
    let d = Weights { drop_danger: 0, phase_board: 0, safe_checks: 0, boxed_king: 0, pocket_bonus: 100, ..Weights::DEFAULT };
    let sets = [
        d,
        Weights::OFF,
        Weights { pocket_wait: 100, ..d },
        Weights { king_danger: 300, drop_threat: 300, mobility: 200, ..d },
    ];
    let mut diffs = 0;
    for w in &sets {
        for g in &games {
            if evaluate_with(g, w) != eval_reference::reference_evaluate_with(g, w) {
                diffs += 1;
            }
        }
    }
    println!("differences: {diffs} of {}", games.len() * sets.len());

    let new = time("new", &games, rounds, &|g| evaluate_with(g, &d));
    let old = time("reference", &games, rounds, &|g| eval_reference::reference_evaluate_with(g, &d));
    println!("speed-up {:.2}x", old / new);
    time("default", &games, rounds, &|g| evaluate_with(g, &Weights::DEFAULT));
    // The per-board cache: these positions come from playouts, so neighbours share boards less
    // often than a search's parent and child do.
    time("cached", &games, rounds, &|g| evaluate(g));
    let bx = Weights { boxed_king: 100, ..Weights::DEFAULT };
    time("+boxed_king", &games, rounds, &|g| evaluate_with(g, &bx));
}
