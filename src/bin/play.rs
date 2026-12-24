//! Play candidate vs baseline games (2 s per move) and write them as bughouse PGN.
//!
//! usage: play <out-prefix> <games> <movetime-ms> <max-plies>
//! Writes <out-prefix>-1.bpgn, <out-prefix>-2.bpgn, ... Each game is written when it ends.
//!
//! Move tokens follow pychess's bpgn: cycle number, board letter, '.', SAN.
//! Board letter: A/B for White's move on that board, a/b for Black's.
//! Moves are listed in the game's seat order (default SYM: A-White, B-White, A-Black, B-Black;
//! BUGHOUSE_ORDER selects another, or delay, where they are listed as played). Replay them with the same BUGHOUSE_ORDER.

use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use bughouse_uci::eval::{evaluate, evaluate_material};
use bughouse_uci::game::Game;
use bughouse_uci::search::{search, Control};
use shakmaty::san::SanPlus;
use shakmaty::{Color, Move, Position};

fn seat_letter(board: usize, colour: Color) -> char {
    match (board, colour) {
        (0, Color::White) => 'A',
        (1, Color::White) => 'B',
        (1, Color::Black) => 'b',
        _ => 'a',
    }
}

fn play_game(candidate_team: u8, movetime: Duration, max_plies: usize) -> (Vec<String>, Option<i32>) {
    let mut game = Game::start_timed(bughouse_uci::game::Timing::from_env());
    let mut tokens = Vec::new();
    let mut plies = 0;
    let mut result = None;
    while game.result.is_none() && plies < max_plies {
        let eval: &(dyn Fn(&Game) -> i32 + Sync) = if game.team_to_move() == candidate_team { &evaluate } else { &evaluate_material };
        let stop = AtomicBool::new(false);
        let control = Control { stop: &stop, deadline: Some(Instant::now() + movetime), eval };
        let res = search(&game, 64, 1, &control, |_| {});
        let Some(m): Option<Move> = res.best else {
            // Under Delay: the side to move is stuck and cannot be saved. The score says who won.
            result = Some(res.score);
            break;
        };
        let board = res.best_board;
        let colour = game.boards[board].turn();

        let mut scratch = game.boards[board].clone();
        let san = SanPlus::from_move_and_play_unchecked(&mut scratch, m.clone());
        let cycle = plies / 4 + 1;
        // SAN omits the pawn letter, including for pawn drops ("@c4"). bpgn writes "P@c4".
        let san_text = san.to_string();
        let san_text = if san_text.starts_with('@') { format!("P{san_text}") } else { san_text };
        tokens.push(format!("{cycle}{}. {san_text}", seat_letter(board, colour)));

        game = game.play_real(board, m).expect("the search returns legal moves");
        plies += 1;
    }
    (tokens, game.result.or(result))
}

fn write_bpgn(path: &str, tokens: &[String], result: Option<i32>, game_no: usize, candidate_team: u8) {
    let result_text = match result {
        Some(v) if v > 0 => "1-0",
        Some(v) if v < 0 => "0-1",
        Some(_) => "1/2-1/2",
        None => "*",
    };
    // Team 1 is A-White and B-Black; team 2 is B-White and A-Black.
    let (white_a, black_b, white_b, black_a) = if candidate_team == 1 {
        ("candidate", "candidate", "baseline", "baseline")
    } else {
        ("baseline", "baseline", "candidate", "candidate")
    };
    let mut out = String::new();
    out.push_str("[Event \"bughouse-uci self-play match\"]\n");
    out.push_str("[Site \"local\"]\n");
    out.push_str("[Date \"2026.12.20\"]\n");
    out.push_str(&format!("[Round \"{game_no}\"]\n"));
    out.push_str(&format!("[WhiteA \"{white_a}\"]\n"));
    out.push_str(&format!("[BlackA \"{black_a}\"]\n"));
    out.push_str(&format!("[WhiteB \"{white_b}\"]\n"));
    out.push_str(&format!("[BlackB \"{black_b}\"]\n"));
    out.push_str(&format!("[Result \"{result_text}\"]\n\n"));

    let mut line = String::new();
    for token in tokens {
        if !line.is_empty() && line.len() + 1 + token.len() > 80 {
            out.push_str(&line);
            out.push('\n');
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(token);
    }
    if !line.is_empty() {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(result_text);
    out.push('\n');
    std::fs::File::create(path).and_then(|mut f| f.write_all(out.as_bytes())).expect("write pgn");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!("usage: play <out-prefix> <games> <movetime-ms> <max-plies>");
        std::process::exit(2);
    }
    let prefix = &args[1];
    let games: usize = args[2].parse().expect("games");
    let movetime = Duration::from_millis(args[3].parse().expect("movetime-ms"));
    let max_plies: usize = args[4].parse().expect("max-plies");

    std::thread::scope(|scope| {
        for i in 0..games {
            let prefix = prefix.clone();
            scope.spawn(move || {
                let candidate_team = if i % 2 == 0 { 1 } else { 2 };
                let (tokens, result) = play_game(candidate_team, movetime, max_plies);
                let path = format!("{prefix}-{}.bpgn", i + 1);
                write_bpgn(&path, &tokens, result, i + 1, candidate_team);
                println!("wrote {path}: {} plies, result {:?}", tokens.len(), result);
            });
        }
    });
}
