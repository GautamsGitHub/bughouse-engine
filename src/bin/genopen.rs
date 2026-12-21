//! Generate balanced openings for ablation: "fenA | fenB" per line on stdout.
//!
//! usage: genopen <count> <seed> <min-plies> <max-plies> [max-imbalance-cp]
//!
//! Each opening is random legal play from the start position for min..=max plies in the fixed
//! order. It is kept only if a depth-2 material-only search scores it within `max-imbalance-cp`
//! (default 120) for team 1, so neither team starts a piece up or with a piece hanging.

use std::sync::atomic::AtomicBool;

use bughouse_uci::eval::evaluate_material;
use bughouse_uci::game::Game;
use bughouse_uci::search::{search, Control};
use shakmaty::{fen::Fen, EnPassantMode};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: genopen <count> <seed> <min-plies> <max-plies> [max-imbalance-cp]");
        std::process::exit(2);
    }
    let count: usize = args[1].parse().unwrap();
    let mut rng = Lcg(args[2].parse().unwrap());
    let min_plies: usize = args[3].parse().unwrap();
    let max_plies: usize = args[4].parse().unwrap();
    let limit: i32 = args.get(5).map_or(120, |s| s.parse().unwrap());

    let mut written = 0;
    while written < count {
        let target = min_plies + rng.next() as usize % (max_plies - min_plies + 1);
        let mut game = Game::start();
        let mut ok = true;
        for _ in 0..target {
            let moves = game.legal_moves();
            if moves.is_empty() || game.result.is_some() {
                ok = false;
                break;
            }
            game = game.push(moves[rng.next() as usize % moves.len()].clone());
        }
        if !ok || game.result.is_some() {
            continue;
        }
        let stop = AtomicBool::new(false);
        let control = Control { stop: &stop, deadline: None, eval: &evaluate_material };
        let res = search(&game, 2, 1, &control, |_| {});
        if res.score.abs() > limit {
            continue;
        }
        let a = Fen::from_position(&game.boards[0], EnPassantMode::Legal);
        let b = Fen::from_position(&game.boards[1], EnPassantMode::Legal);
        println!("{a} | {b}");
        written += 1;
    }
}
