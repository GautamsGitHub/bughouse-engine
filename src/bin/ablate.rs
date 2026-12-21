//! Ablation: each weight variant of the evaluation against the material-only baseline.
//!
//! usage: ablate <openings-file> <openings-used> <depth> <workers> [config-name ...]
//!
//! Fixed depth, so games are deterministic. Each opening is played twice, colours swapped.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::io::BufRead;

use bughouse_uci::eval::{evaluate_material, evaluate_with, Weights};
use bughouse_uci::game::Game;
use bughouse_uci::search::{search, Control};

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    Win,
    Draw,
    Loss,
}

fn classify(result: i32, candidate_team: u8) -> Outcome {
    match result.signum() {
        0 => Outcome::Draw,
        1 if candidate_team == 1 => Outcome::Win,
        -1 if candidate_team == 2 => Outcome::Win,
        _ => Outcome::Loss,
    }
}

fn play_game(opening: &Game, candidate_team: u8, w: &Weights, depth: u32, max_plies: usize) -> Outcome {
    let candidate = |g: &Game| evaluate_with(g, w);
    let mut game = opening.clone();
    let mut plies = 0;
    loop {
        if let Some(result) = game.result {
            return classify(result, candidate_team);
        }
        if plies >= max_plies {
            return Outcome::Draw;
        }
        let eval: &(dyn Fn(&Game) -> i32 + Sync) = if game.team_to_move() == candidate_team {
            &candidate
        } else {
            &evaluate_material
        };
        let stop = AtomicBool::new(false);
        let control = Control { stop: &stop, deadline: None, eval };
        match search(&game, depth, 1, &control, |_| {}).best {
            Some(m) => game = game.push(m),
            None => return Outcome::Draw,
        }
        plies += 1;
    }
}

fn configs() -> Vec<(&'static str, Weights)> {
    let d = Weights::DEFAULT;
    vec![
        ("default", d),
        ("all off", Weights::OFF),
        ("no pocket_wait", Weights { pocket_wait: 0, ..d }),
        ("no pocket_pawn", Weights { pocket_pawn: 0, ..d }),
        ("no centre", Weights { centre: 0, ..d }),
        ("no mobility", Weights { mobility: 0, ..d }),
        ("no bishop_pair", Weights { bishop_pair: 0, ..d }),
        ("no rook_files", Weights { rook_files: 0, ..d }),
        ("no passed", Weights { passed: 0, ..d }),
        ("no structure", Weights { structure: 0, ..d }),
        ("no shelter", Weights { shelter: 0, ..d }),
        ("no king_danger", Weights { king_danger: 0, ..d }),
        ("no drop_threat", Weights { drop_threat: 0, ..d }),
        ("king_danger 25", Weights { king_danger: 25, ..d }),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let openings_path = &args[1];
    let used: usize = args[2].parse().expect("openings-used");
    let depth: u32 = args[3].parse().expect("depth");
    let workers: usize = args[4].parse().expect("workers");
    let only: Vec<&str> = args[5..].iter().map(String::as_str).collect();

    let openings: Vec<Game> = std::io::BufReader::new(std::fs::File::open(openings_path).unwrap())
        .lines()
        .take(used)
        .map(|l| {
            let l = l.unwrap();
            let (a, b) = l.split_once('|').unwrap();
            Game::from_fens(a.trim(), b.trim()).unwrap()
        })
        .collect();

    let selected: Vec<(&str, Weights)> = configs()
        .into_iter()
        .filter(|(name, _)| only.is_empty() || only.contains(name))
        .collect();

    // One job per (config, opening, colour).
    let jobs: Vec<(usize, usize, u8)> = (0..selected.len())
        .flat_map(|c| (0..openings.len()).flat_map(move |o| [(c, o, 1u8), (c, o, 2u8)]))
        .collect();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Vec<Outcome>>> = Mutex::new(vec![Vec::new(); selected.len()]);

    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            scope.spawn(|| loop {
                let j = next.fetch_add(1, Ordering::Relaxed);
                if j >= jobs.len() {
                    break;
                }
                let (c, o, team) = jobs[j];
                let outcome = play_game(&openings[o], team, &selected[c].1, depth, 300);
                results.lock().unwrap()[c].push(outcome);
            });
        }
    });

    let results = results.into_inner().unwrap();
    println!("depth {depth}, {} openings x 2 colours per config", openings.len());
    for ((name, _), outcomes) in selected.iter().zip(results.iter()) {
        let n = outcomes.len() as f64;
        let (w, d, l) = outcomes.iter().fold((0, 0, 0), |(w, d, l), o| match o {
            Outcome::Win => (w + 1, d, l),
            Outcome::Draw => (w, d + 1, l),
            Outcome::Loss => (w, d, l + 1),
        });
        let x = |o: &Outcome| match o {
            Outcome::Win => 1.0,
            Outcome::Draw => 0.5,
            Outcome::Loss => 0.0,
        };
        let score = outcomes.iter().map(x).sum::<f64>() / n;
        let var = outcomes.iter().map(|o| (x(o) - score).powi(2)).sum::<f64>() / n;
        let se = (var / n).sqrt();
        let elo = -400.0 * (1.0 / score - 1.0).log10();
        let ci = 1.96 * se * 400.0 / (std::f64::consts::LN_10 * score * (1.0 - score));
        println!("{name:<18} W {w:>2} D {d:>2} L {l:>2} | score {score:.3} | Elo {elo:+6.0} +/- {ci:.0}");
    }
}
