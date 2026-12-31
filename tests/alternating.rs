//! The Alternating format of `Session`: who may move, when the game ends, and taking back.

use bughouse_uci::game::{Game, SeatOrder, Timing};
use bughouse_uci::session::{result_text, state_json, Format, Session};

fn session(team: u8) -> Session {
    let mut st = Session::new(SeatOrder::default());
    assert!(st.request(&format!("/new?team={team}&format=alternating")));
    assert_eq!(st.format(), Format::Alternating);
    st
}

fn from(team: u8, a: &str, b: &str) -> Session {
    let mut st = session(team);
    st.snaps[0].game = Game::from_fens_timed(a, b, Timing::Delay).unwrap();
    st
}

/// Plays a move for whichever team is on move on the board.
fn play(st: &mut Session, board: usize, uci: &str) {
    let human = st.team;
    st.team = st.game().pending(board).1;
    st.request(&format!("/move?board={board}&uci={uci}"));
    assert_eq!(st.message, "", "{uci} on {board}");
    st.team = human;
}

/// (team, board) pairs that may move now.
fn movers(st: &Session) -> Vec<(u8, usize)> {
    [(1, 0), (1, 1), (2, 0), (2, 1)].into_iter().filter(|&(t, b)| st.may_move(t, b)).collect()
}

#[test]
fn teams_alternate_and_choose_the_board() {
    for (first, second) in [((0, "e7e5"), (1, "e2e4")), ((1, "e2e4"), (0, "e7e5"))] {
        let mut st = session(1);
        assert_eq!(movers(&st), [(1, 0)], "only A-White may start");
        play(&mut st, 0, "e2e4");
        assert_eq!(movers(&st), [(2, 0), (2, 1)]);
        play(&mut st, first.0, first.1);
        assert_eq!(movers(&st), [(2, second.0)], "no reply before the turn is complete");
        // Team 1 is on move on the first board, but it is not its turn.
        st.request(&format!("/move?board={}&uci=d2d4", first.0));
        assert_eq!(st.message, "Not your turn.");
        play(&mut st, second.0, second.1);
        assert_eq!(movers(&st), [(1, 0), (1, 1)]);
        play(&mut st, 1, "e7e5");
        assert_eq!(movers(&st), [(1, 0)]);
        play(&mut st, 0, "g1f3");
        assert_eq!(movers(&st), [(2, 0), (2, 1)]);
        assert!(state_json(&st).contains("\"format\":\"alternating\""));
    }
}

#[test]
fn undo_takes_back_one_move_of_yours() {
    let mut st = session(1);
    for (board, uci) in [(0, "e2e4"), (0, "e7e5"), (1, "e2e4"), (1, "e7e5")] {
        play(&mut st, board, uci);
    }
    st.request("/undo"); // the first half of the turn
    assert_eq!((st.snaps.len(), movers(&st)), (4, vec![(1, 0), (1, 1)]));
    st.request("/undo"); // the engine's turn and the move before it
    assert_eq!((st.snaps.len(), movers(&st)), (1, vec![(1, 0)]));
}

const MATED: &str = "6k1/8/8/8/8/8/5PPP/r5K1[] w - - 0 1";
const MATING: &str = "6k1/8/8/8/8/8/r4PPP/6K1[] b - - 0 1";
const KNIGHT: &str = "4k3/8/8/3p4/4N3/8/8/4K3[] b - - 0 1";

#[test]
fn a_stuck_player_is_saved_or_lost_within_the_turn() {
    // Team 2: B-White is mated, and A-Black can take a knight for it.
    let mut st = from(2, KNIGHT, MATED);
    assert_eq!((movers(&st), result_text(&st)), (vec![(2, 0)], None));
    play(&mut st, 0, "d5e4");
    assert_eq!((movers(&st), result_text(&st)), (vec![(2, 1)], None));
    play(&mut st, 1, "N@f1");
    assert_eq!((movers(&st), result_text(&st)), (vec![(1, 0), (1, 1)], None));

    let mut st = from(2, KNIGHT, MATED);
    play(&mut st, 0, "e8d8");
    assert!(movers(&st).is_empty());
    assert_eq!(result_text(&st).as_deref(), Some("Engine wins: checkmate on board B"));

    // Mated on board A at the end of a turn: over at once if B-Black has nothing to capture.
    let mut st = from(1, MATING, "4k3/8/8/8/8/8/8/4K3[] b - - 0 1");
    assert_eq!(movers(&st), [(2, 0)]);
    play(&mut st, 0, "a2a1");
    assert_eq!(result_text(&st).as_deref(), Some("Engine wins: checkmate on board A"));
}

#[test]
fn a_blockable_mate_ends_the_game_when_nothing_can_be_captured() {
    // A-White completes team 1's turn after B-Black mated: team 2 has no capture on board A.
    let mut st = from(1, "4k3/8/8/8/8/8/8/4K3[] w - - 0 1", MATING);
    play(&mut st, 1, "a2a1");
    assert_eq!(result_text(&st), None, "team 1 still has a move");
    assert_eq!(movers(&st), [(1, 0)]);
    play(&mut st, 0, "e1e2");
    assert_eq!(result_text(&st).as_deref(), Some("You win: checkmate on board B"));
}
