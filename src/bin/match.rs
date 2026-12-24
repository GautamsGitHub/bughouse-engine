//! Match runner: candidate evaluator (`evaluate`) against the material-only baseline.
//!
//! usage: match <openings-file> <games> <movetime-ms> <workers> <max-plies>
//!
//! Each side searches with its own evaluator and gets a fixed time per move. Games start from the
//! openings file (one "fenA | fenB" per line) and colours are swapped on each pair of games.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bughouse_uci::eval::{evaluate, evaluate_material};
use bughouse_uci::game::Game;
use bughouse_uci::search::{search, Control};

#[derive(Clone, Copy, PartialEq, Debug)]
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

/// Play one game from `opening`. Returns the outcome and the number of plies played.
fn play_game(opening: &Game, candidate_team: u8, movetime: Duration, max_plies: usize) -> (Outcome, usize) {
    let mut game = opening.clone();
    let mut plies = 0;
    loop {
        if let Some(result) = game.result {
            return (classify(result, candidate_team), plies);
        }
        if plies >= max_plies {
            return (Outcome::Draw, plies);
        }
        let eval: &(dyn Fn(&Game) -> i32 + Sync) = if game.team_to_move() == candidate_team { &evaluate } else { &evaluate_material };
        let stop = AtomicBool::new(false);
        let control = Control {
            stop: &stop,
            deadline: Some(Instant::now() + movetime),
            eval,
        };
        let res = search(&game, 64, 1, &control, |_| {});
        match res.best {
            Some(m) => game = game.play_real(res.best_board, m).expect("the search returns legal moves"),
            // Under Delay: the side to move is stuck and cannot be saved. The score says who won.
            None => return (classify(res.score, candidate_team), plies),
        }
        plies += 1;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 6 {
        eprintln!("usage: match <openings-file> <games> <movetime-ms> <workers> <max-plies>");
        std::process::exit(2);
    }
    let games: usize = args[2].parse().expect("games");
    let movetime = Duration::from_millis(args[3].parse().expect("movetime-ms"));
    let workers: usize = args[4].parse().expect("workers");
    let max_plies: usize = args[5].parse().expect("max-plies");

    let openings: Vec<Game> = std::io::BufReader::new(std::fs::File::open(&args[1]).expect("openings"))
        .lines()
        .map(|l| {
            let l = l.unwrap();
            let (a, b) = l.split_once('|').expect("fenA | fenB");
            Game::from_fens_timed(a.trim(), b.trim(), bughouse_uci::game::Timing::from_env()).expect("opening FEN")
        })
        .collect();
    assert!(!openings.is_empty(), "no openings");

    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Outcome>> = Mutex::new(Vec::new());
    let started = Instant::now();

    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= games {
                    break;
                }
                let opening = &openings[(i / 2) % openings.len()];
                let candidate_team = if i % 2 == 0 { 1 } else { 2 };
                let (outcome, plies) = play_game(opening, candidate_team, movetime, max_plies);
                println!("game {i}: candidate team {candidate_team}, {outcome:?} in {plies} plies");
                let _ = std::io::stdout().flush();
                results.lock().unwrap().push(outcome);
            });
        }
    });

    let outcomes = results.into_inner().unwrap();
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
    let elo_ci = 1.96 * se * 400.0 / (std::f64::consts::LN_10 * score * (1.0 - score));
    println!(
        "W {w} D {d} L {l} | score {:.3} | Elo {:+.0} +/- {:.0} (95%) | {:.0}s",
        score,
        elo,
        elo_ci,
        started.elapsed().as_secs_f64()
    );
}
