//! Size of each evaluation term in positions from real games.
//!
//! usage: evalstats <openings-file> <openings-used> <depth>
//!
//! Plays default against material from each opening (both colours) at fixed depth and records
//! every position. For each term, its contribution is evaluate(default) - evaluate(default with the
//! term off), from team 1's point of view. Prints how often it is non-zero, its mean absolute size,
//! percentiles and maximum.

use std::io::BufRead;
use std::sync::atomic::AtomicBool;

use bughouse_uci::eval::{evaluate_material, evaluate_with, Weights};
use bughouse_uci::game::Game;
use bughouse_uci::search::{search, Control};

const TERMS: [&str; 11] = [
    "pocket_wait",
    "pocket_pawn",
    "centre",
    "mobility",
    "bishop_pair",
    "rook_files",
    "passed",
    "structure",
    "shelter",
    "king_danger",
    "drop_threat",
];

fn without(term: &str) -> Weights {
    let mut w = Weights::DEFAULT;
    match term {
        "pocket_wait" => w.pocket_wait = 0,
        "pocket_pawn" => w.pocket_pawn = 0,
        "centre" => w.centre = 0,
        "mobility" => w.mobility = 0,
        "bishop_pair" => w.bishop_pair = 0,
        "rook_files" => w.rook_files = 0,
        "passed" => w.passed = 0,
        "structure" => w.structure = 0,
        "shelter" => w.shelter = 0,
        "king_danger" => w.king_danger = 0,
        "drop_threat" => w.drop_threat = 0,
        _ => unreachable!(),
    }
    w
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let used: usize = args[2].parse().unwrap();
    let depth: u32 = args[3].parse().unwrap();
    let openings: Vec<Game> = std::io::BufReader::new(std::fs::File::open(&args[1]).unwrap())
        .lines()
        .take(used)
        .map(|l| {
            let l = l.unwrap();
            let (a, b) = l.split_once('|').unwrap();
            Game::from_fens(a.trim(), b.trim()).unwrap()
        })
        .collect();

    let positions: Vec<Game> = std::thread::scope(|s| {
        let handles: Vec<_> = openings
            .iter()
            .flat_map(|o| [(o, 1u8), (o, 2u8)])
            .map(|(o, team)| {
                s.spawn(move || {
                    let mut out = Vec::new();
                    let mut g = o.clone();
                    let def = |g: &Game| evaluate_with(g, &Weights::DEFAULT);
                    for _ in 0..300 {
                        if g.result.is_some() {
                            break;
                        }
                        out.push(g.clone());
                        let eval: &(dyn Fn(&Game) -> i32 + Sync) =
                            if g.team_to_move() == team { &def } else { &evaluate_material };
                        let stop = AtomicBool::new(false);
                        let c = Control { stop: &stop, deadline: None, eval };
                        match search(&g, depth, 1, &c, |_| {}).best {
                            Some(m) => g = g.push(m),
                            None => break,
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });

    println!("{} positions", positions.len());
    let report = |name: &str, mut v: Vec<i32>| {
        let n = v.len();
        let nonzero = v.iter().filter(|&&x| x != 0).count();
        let mean_abs = v.iter().map(|x| x.abs() as f64).sum::<f64>() / n as f64;
        v.sort_by_key(|x| x.abs());
        let p = |q: f64| v[((n - 1) as f64 * q) as usize].abs();
        println!(
            "{name:<12} nonzero {:>5.1}% | mean|x| {mean_abs:>6.1} | p50 {:>4} p90 {:>4} p99 {:>5} max {:>5}",
            100.0 * nonzero as f64 / n as f64,
            p(0.5),
            p(0.9),
            p(0.99),
            p(1.0)
        );
    };
    let full: Vec<i32> = positions.iter().map(|g| evaluate_with(g, &Weights::DEFAULT)).collect();
    let mat: Vec<i32> = positions.iter().map(evaluate_material).collect();
    report("material", mat.clone());
    report("positional", full.iter().zip(&mat).map(|(f, m)| f - m).collect());
    for term in TERMS {
        let w = without(term);
        report(term, positions.iter().zip(&full).map(|(g, f)| f - evaluate_with(g, &w)).collect());
    }
}
