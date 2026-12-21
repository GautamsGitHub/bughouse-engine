//! Deterministic test positions: random playouts from the balanced openings. Random moves give
//! many captures, full pockets, drops near kings and odd material, which is what an
//! equivalence test needs. Shared by tests/eval_identical.rs and src/bin/evalbench.rs.
#![allow(dead_code)]

use bughouse_uci::game::Game;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    pub fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

pub fn openings() -> Vec<Game> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/openings/balanced1000.txt"))
        .expect("openings/balanced1000.txt");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (a, b) = l.split_once('|').unwrap();
            Game::from_fens(a.trim(), b.trim()).unwrap()
        })
        .collect()
}

/// About `n` positions: from each opening in turn, a random playout of up to 120 plies, keeping
/// every position along the way (including the final one, which may be mate or stalemate).
pub fn random_positions(n: usize, seed: u64) -> Vec<Game> {
    let openings = openings();
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    while out.len() < n {
        let mut g = openings[i % openings.len()].clone();
        i += 1;
        let len = 10 + rng.below(110);
        for _ in 0..len {
            out.push(g.clone());
            if g.result.is_some() || out.len() >= n {
                break;
            }
            let moves = g.legal_moves();
            if moves.is_empty() {
                break;
            }
            g = g.push(moves[rng.below(moves.len())].clone());
        }
    }
    out
}
