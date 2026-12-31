//! `Timing::Delay`: waiting mates, move pairs in either order, and the search against brute force.

use bughouse_uci::eval::evaluate_material;
use bughouse_uci::game::{Game, Timing, MATE, START_FEN};
use bughouse_uci::search::{search_with, Control, Options, SearchResult, TranspositionTable};
use shakmaty::{uci::UciMove, Move, Position};
use std::sync::atomic::AtomicBool;

/// Side to move is mated on the back rank, and any piece but a pawn could block.
const MATED: &str = "6k1/8/8/8/8/8/5PPP/r5K1[] w - - 0 1";
/// One move before `MATED`.
const MATING: &str = "6k1/8/8/8/8/8/r4PPP/6K1[] b - - 0 1";
/// Black can capture a knight, or only a pawn.
const KNIGHT: &str = "4k3/8/8/3p4/4N3/8/8/4K3[] b - - 0 1";
const PAWN: &str = "4k3/8/8/3p4/4P3/8/8/4K3[] b - - 0 1";

fn game(a: &str, b: &str) -> Game {
    Game::from_fens_timed(a, b, Timing::Delay).unwrap()
}

fn mv(g: &Game, board: usize, uci: &str) -> Move {
    uci.parse::<UciMove>().unwrap().to_move(&g.boards[board]).unwrap()
}

fn search(g: &Game, depth: u32, threads: usize, opts: Options) -> SearchResult {
    let stop = AtomicBool::new(false);
    let control = Control { stop: &stop, deadline: None, eval: &evaluate_material };
    search_with(g, depth, threads, &control, opts, &TranspositionTable::new(1), |_| {})
}

fn is_mate(score: i32) -> bool {
    score.abs() > MATE - 1000
}

#[test]
fn stuck_a_is_rescued_by_b() {
    let g = game(MATED, KNIGHT);
    assert_eq!((g.phase, g.result, g.is_stuck(0)), (3, None, true));
    let saved = g.push(mv(&g, 1, "d5e4"));
    assert_eq!(saved.result, None);
    assert_eq!(saved.legal_moves().len(), 5); // a knight on b1 to f1
    assert_eq!(g.push(mv(&g, 1, "e8d8")).result, Some(-MATE));
    let res = search(&g, 2, 1, Options::default());
    assert_eq!((res.best, res.best_board), (Some(mv(&g, 1, "d5e4")), 1));
    assert!(!is_mate(res.score));
    // A pawn cannot be dropped on the back rank.
    let g = game(MATED, PAWN);
    assert_eq!(g.push(mv(&g, 1, "d5e4")).result, Some(-MATE));
}

#[test]
fn stuck_b_is_rescued_by_a() {
    let g = game(KNIGHT, MATED);
    assert_eq!((g.phase, g.result, g.is_stuck(1)), (1, None, true));
    for depth in 1..=3 {
        let res = search(&g, depth, 2, Options::default());
        assert_eq!((res.best, res.best_board), (Some(mv(&g, 0, "d5e4")), 0));
        assert!(!is_mate(res.score));
    }
    let saved = g.push_swap(mv(&g, 0, "d5e4"));
    assert_eq!((saved.phase, saved.result, saved.legal_moves().len()), (4, None, 5));
    // Nothing helps: lost in the model, but the players may still have time on the clock.
    let g = game(PAWN, MATED);
    assert_eq!((g.result, g.model_result()), (None, Some(MATE)));
    assert_eq!(search(&g, 2, 1, Options::default()).best, None);
}

#[test]
fn mates_become_final_at_the_right_time() {
    // B-Black mates in the first half of the turn. A-White still moves, then B-White is lost
    // unless A-Black can feed it a piece.
    let a = "7k/8/8/1p1p4/N3N3/8/8/4K3[] w - - 0 1";
    let g = game(a, MATING);
    let mated = g.push(mv(&g, 1, "a2a1"));
    assert_eq!((mated.phase, mated.result), (0, None));
    assert_eq!(mated.push(mv(&mated, 0, "e1e2")).result, None);
    let g = game("7k/8/8/8/N3N3/8/8/4K3[] w - - 0 1", MATING);
    let mated = g.push(mv(&g, 1, "a2a1"));
    assert_eq!(mated.push(mv(&mated, 0, "e1e2")).result, Some(MATE));

    // A mate next to the king ends the game at once, in the search and in real play.
    let g = game("6k1/8/2q5/8/8/7b/8/6K1[] b - - 0 1", KNIGHT);
    let m = mv(&g, 0, "c6g2");
    assert_eq!(g.push(m).result, Some(-MATE));
    assert_eq!(g.play_on(0, m).unwrap().result, Some(-MATE));
}

#[test]
fn quiescence_does_not_call_a_blockable_mate_final() {
    // A-Black, second half: a2a1 mates only if B-Black has no piece to capture.
    assert!(!is_mate(search(&game(MATING, KNIGHT), 1, 1, Options::default()).score));
    assert!(is_mate(search(&game(MATING, PAWN), 1, 1, Options::default()).score));
    // The same with the stuck seat on board B: White on A can save only one of its knights.
    let a = "7k/8/8/1p1p4/N3N3/8/8/4K3[] w - - 0 1";
    assert!(!is_mate(search(&game(a, MATING), 2, 1, Options::default()).score));
    let a = "7k/8/8/8/N3N3/8/8/4K3[] w - - 0 1";
    assert!(is_mate(search(&game(a, MATING), 2, 1, Options::default()).score));
}

#[test]
fn no_legal_move_is_a_loss_unless_a_piece_comes() {
    let stuck = "k7/8/8/8/8/1q6/8/K7[] w - - 0 1";
    let quiet = "4k3/8/8/8/8/8/8/4K3[] b - - 0 1";
    // The stuck seat is on board B, then on board A. Its team is 2, then 1.
    for (stuck_board, loss) in [(1, MATE), (0, -MATE)] {
        let with = |other: &str| if stuck_board == 1 { game(other, stuck) } else { game(stuck, other) };
        let g = with(KNIGHT);
        assert_eq!((g.result, g.model_result()), (None, None));
        for depth in 1..=3 {
            let res = search(&g, depth, 1, Options::default());
            assert_eq!((res.best, res.best_board), (Some(mv(&g, 1 - stuck_board, "d5e4")), 1 - stuck_board));
            assert!(!is_mate(res.score));
        }
        assert_eq!((with(quiet).result, with(quiet).model_result()), (None, Some(loss)));
    }
    // A fixed order still counts it as a draw.
    assert_eq!(Game::from_fens(stuck, quiet).unwrap().result, Some(0));
}

/// Qg7 is a mate that no drop can block. In the second one it also captures a knight.
const LATE_MATE: &str = "6k1/8/7B/8/8/2Q5/8/6K1[] w - - 0 1";
const LATE_MATE_CAPTURE: &str = "6k1/6n1/7B/8/8/2Q5/8/6K1[] w - - 0 1";
/// Black is mated, and a drop could block.
const MATED_BLACK: &str = "R5k1/5ppp/8/8/8/8/8/6K1[] b - - 0 1";
/// Black is only in check.
const CHECKED_BLACK: &str = "R5k1/5pp1/8/8/8/8/8/6K1[] b - - 0 1";

#[test]
fn a_mate_does_not_save_a_partner_who_is_already_mated() {
    // The mating seat is on board A (team 1), then on board B (team 2).
    for (board, win) in [(0, MATE), (1, -MATE)] {
        let with = |mating: &str, partner: &str| if board == 0 { game(mating, partner) } else { game(partner, mating) };
        let g = with(LATE_MATE, MATED_BLACK);
        assert_eq!((g.result, g.model_result()), (None, Some(-win)));
        assert_eq!(search(&g, 2, 1, Options::default()).score, -win);
        assert_eq!(g.play_on(board, mv(&g, board, "c3g7")).unwrap().result, Some(-win));
        // The mate also feeds the partner, or the partner can get out of check alone.
        for g in [with(LATE_MATE_CAPTURE, MATED_BLACK), with(LATE_MATE, CHECKED_BLACK)] {
            assert_eq!((g.result, g.model_result()), (None, None));
            assert_eq!(g.play_on(board, mv(&g, board, "c3g7")).unwrap().result, Some(win));
            let res = search(&g, 2, 1, Options::default());
            assert!(is_mate(res.score) && res.score.signum() == win.signum(), "{}", res.score);
        }
    }
}

/// Small deterministic generator for random play.
fn next(seed: &mut u64) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as usize
}

#[test]
fn both_orders_of_a_pair_give_the_same_position() {
    let mut seed = 7;
    let mut pairs = 0;
    for _ in 0..40 {
        let mut g = Game::start_timed(Timing::Delay);
        for _ in 0..80 {
            if g.pending(0).1 == g.pending(1).1 {
                let (a, b) = (g.boards[0].legal_moves(), g.boards[1].legal_moves());
                if a.is_empty() || b.is_empty() {
                    break;
                }
                let (a, b) = (a[next(&mut seed) % a.len()], b[next(&mut seed) % b.len()]);
                let a_first = g.play_on(0, a).and_then(|g| g.play_on(1, b));
                let b_first = g.play_on(1, b).and_then(|g| g.play_on(0, a));
                let (Some(x), Some(y)) = (a_first, b_first) else { break };
                assert_eq!((x.phase, x.hash()), (y.phase, y.hash()));
                assert_eq!(x.hash(), x.hash_from_scratch());
                pairs += 1;
                g = x;
            } else {
                // Only at the start: White's first move on board A.
                let m = g.boards[0].legal_moves()[next(&mut seed) % 20];
                g = g.play_on(0, m).unwrap();
            }
        }
    }
    assert!(pairs > 500, "{pairs}");
}

/// Mate scores differ in distance between the two orders, so only the winner is compared.
fn clamp(score: i32) -> i32 {
    if is_mate(score) { score.signum() * MATE } else { score }
}

/// Team minimax over real moves, with both orders tried in every pair and no swap rules, down to
/// the last move of a turn, which is a depth-1 search. The rules for players who cannot move are
/// written out again here rather than taken from the model.
fn brute(g: &Game, depth: u32) -> i32 {
    let (_, team) = g.pending(g.seat_to_move().0);
    let first_half = g.pending(0).1 == g.pending(1).1;
    let boards: &[usize] = if first_half { &[0, 1] } else { &[g.seat_to_move().0] };
    // Nobody left who can move or feed a piece. This comes before a mate by the partner.
    if boards.iter().all(|&b| g.boards[b].legal_moves().is_empty()) {
        return if team == 1 { -MATE } else { MATE };
    }
    if let Some(r) = g.result {
        return r;
    }
    if depth == 1 {
        assert!(!first_half, "leaves must fall at the end of a turn");
        return clamp(search(g, 1, 1, Options::plain()).score);
    }
    let values = boards.iter().flat_map(|&board| {
        g.boards[board].legal_moves().into_iter().map(move |m| brute(&g.play_on(board, m).unwrap(), depth - 1))
    });
    if team == 1 { values.max() } else { values.min() }.unwrap()
}

fn assert_exact(g: &Game, depth: u32) {
    let want = brute(g, depth);
    for (threads, opts) in [(1, Options::plain()), (1, Options::exact()), (3, Options::exact())] {
        let got = search(g, depth, threads, opts);
        assert_eq!(clamp(got.score), want, "phase {} depth {depth} threads {threads}", g.phase);
    }
}

#[test]
fn search_matches_brute_force_in_both_orders() {
    // From the start of a turn, two moves; from the middle of one, three.
    let positions = std::fs::read_to_string("bench/positions40.txt").unwrap();
    let mut swaps = 0;
    for line in positions.lines().step_by(5) {
        let (a, b) = line.split_once('|').unwrap();
        let g = game(a.trim(), b.trim());
        if g.phase % 2 == 1 {
            swaps += g.swap_moves().len();
            assert_exact(&g, 2);
        } else {
            assert_exact(&g, 3);
            assert_exact(&g.with_team_on_turn(3 - g.team_to_move()).unwrap(), 3);
        }
    }
    assert!(swaps > 0);
    // Few pieces, two whole turns, with mates that can be blocked.
    for (a, b) in [
        (MATED, KNIGHT),
        (KNIGHT, MATED),
        (KNIGHT, "k7/8/8/8/8/1q6/8/K7[] w - - 0 1"),
        ("k7/8/8/8/8/1q6/8/K7[] w - - 0 1", KNIGHT),
    ] {
        assert_exact(&game(a, b), 4);
    }
    // Mates while the partner is mated or in check.
    for mating in [LATE_MATE, LATE_MATE_CAPTURE] {
        for partner in [MATED_BLACK, CHECKED_BLACK] {
            assert_exact(&game(mating, partner), 2);
            assert_exact(&game(partner, mating), 2);
        }
    }
    for g in [game(MATING, KNIGHT), game(MATING, KNIGHT).with_team_on_turn(1).unwrap()] {
        assert_exact(&g, 3);
    }
    assert_exact(&game(START_FEN, START_FEN), 3);
    assert_exact(&game("7k/8/8/1p1p4/N3N3/8/8/4K3[] w - - 0 1", MATING), 4);
}
