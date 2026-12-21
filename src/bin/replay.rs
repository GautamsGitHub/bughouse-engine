//! Replay a bpgn file through this engine's rules and print board FENs at a given token.
//! usage: replay <file.bpgn> [stop-cycle letter, e.g. 8A]
use std::str::FromStr;

use bughouse_uci::game::Game;
use fen_util::fen;
use shakmaty::san::SanPlus;
use shakmaty::{Color, Position};

mod fen_util {
    use shakmaty::{fen::Fen, variant::Crazyhouse, EnPassantMode};
    pub fn fen(board: &Crazyhouse) -> String {
        Fen::from_position(board, EnPassantMode::Legal).to_string()
    }
}

fn pocket(board: &shakmaty::variant::Crazyhouse) -> String {
    let fen = fen(board);
    let start = fen.find('[').unwrap();
    let end = fen.find(']').unwrap();
    fen[start + 1..end].to_string()
}

fn letter_seat(letter: char) -> (usize, Color) {
    match letter {
        'A' => (0, Color::White),
        'B' => (1, Color::White),
        'b' => (1, Color::Black),
        'a' => (0, Color::Black),
        _ => panic!("bad board letter {letter}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&args[1]).expect("file");
    let stop = args.get(2).cloned();
    // Files written before the SYM default follow A, B, b, a: the SKEW order. BUGHOUSE_ORDER
    // selects another (e.g. sym for games written by `play` now).
    let order = match std::env::var("BUGHOUSE_ORDER") {
        Ok(s) if !s.trim().is_empty() => bughouse_uci::game::SeatOrder::parse(&s).expect("BUGHOUSE_ORDER"),
        _ => bughouse_uci::game::SeatOrder::Skew,
    };
    let mut game = Game::start_with(order);
    let tokens: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with('['))
        .flat_map(|l| l.split_whitespace())
        .collect();
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        if t.ends_with('.') && t.len() >= 3 && t.chars().next().unwrap().is_ascii_digit() {
            let token = t.trim_end_matches('.');
            let letter = token.chars().last().unwrap();
            let label = format!("{}{}", &token[..token.len() - 1], letter);
            let (board, colour) = letter_seat(letter);
            if stop.as_deref() == Some("all") {
                println!("{label:>4} {san_text_pre} | A pocket {} | B pocket {}", pocket(&game.boards[0]), pocket(&game.boards[1]), san_text_pre = tokens[i + 1]);
            }
            if stop.as_deref() == Some(label.as_str()) {
                println!("before {label}: A = {}", fen(&game.boards[0]));
                println!("before {label}: B = {}", fen(&game.boards[1]));
            }
            let san_text = tokens[i + 1];
            let san = SanPlus::from_str(san_text).unwrap_or_else(|e| panic!("{san_text}: {e}")).san;
            assert_eq!(game.seat_to_move(), (board, colour), "turn mismatch at {label}");
            let m = san.to_move(&game.boards[board]).unwrap_or_else(|e| panic!("{label} {san_text}: {e}"));
            if !game.legal_moves().contains(&m) {
                panic!("{label} {san_text} illegal here");
            }
            game = game.push(m);
            i += 2;
        } else {
            i += 1;
        }
    }
    println!("replayed OK, result {:?}", game.result);
}
