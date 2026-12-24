//! Clock and timing decisions for the "N-second delay" format: every player has a fixed time per
//! move, the clock restarts in full when it becomes their turn, and nothing is banked. One clock
//! runs on each board. Everything here is pure: the caller passes the current time.

use std::time::{Duration, Instant};

use crate::game::MATE;

/// The two running clocks, one per board, each belonging to whoever is on move there.
#[derive(Debug, Clone)]
pub struct Clock {
    pub per_move: Duration,
    face: Face,
}

#[derive(Debug, Clone, Copy)]
enum Face {
    /// Not started yet, or paused: time left per board.
    Stopped([Duration; 2]),
    /// Deadline per board.
    Running([Instant; 2]),
}

impl Clock {
    /// A stopped clock with full time on both boards.
    pub fn new(per_move: Duration) -> Clock {
        Clock { per_move, face: Face::Stopped([per_move; 2]) }
    }

    /// Clocks running with `left` on each board.
    pub fn running_with(per_move: Duration, left: [Duration; 2], now: Instant) -> Clock {
        Clock { per_move, face: Face::Running(left.map(|d| now + d)) }
    }

    pub fn running(&self) -> bool {
        matches!(self.face, Face::Running(_))
    }

    /// Starts or resumes both boards.
    pub fn start(&mut self, now: Instant) {
        if let Face::Stopped(left) = self.face {
            self.face = Face::Running(left.map(|d| now + d));
        }
    }

    pub fn pause(&mut self, now: Instant) {
        self.face = Face::Stopped([self.left(0, now), self.left(1, now)]);
    }

    /// A move was played on `board`: the opponent there gets the full time.
    pub fn restart(&mut self, board: usize, now: Instant) {
        match &mut self.face {
            Face::Stopped(left) => left[board] = self.per_move,
            Face::Running(deadline) => deadline[board] = now + self.per_move,
        }
    }

    pub fn left(&self, board: usize, now: Instant) -> Duration {
        match self.face {
            Face::Stopped(left) => left[board],
            Face::Running(deadline) => deadline[board].saturating_duration_since(now),
        }
    }

    /// When the player on move on `board` runs out of time. None while stopped.
    pub fn deadline(&self, board: usize) -> Option<Instant> {
        match self.face {
            Face::Stopped(_) => None,
            Face::Running(deadline) => Some(deadline[board]),
        }
    }

    /// The board whose clock ran out first, if any has.
    pub fn expired(&self, now: Instant) -> Option<usize> {
        let Face::Running(deadline) = self.face else { return None };
        let first = if deadline[1] < deadline[0] { 1 } else { 0 };
        (deadline[first] <= now).then_some(first)
    }
}

/// How long before a deadline the engine must have moved: 0.5 s at 10 s per move, less for shorter
/// delays. It covers stopping the search and a few `min_search`es.
pub fn margin(per_move: Duration) -> Duration {
    (per_move / 20).clamp(Duration::from_millis(100), Duration::from_millis(500))
}

/// The shortest search worth starting. It is taken from the margin when no time is left, so at most
/// two of them (a pair of moves) may follow the point where the engine should have moved.
pub fn min_search(per_move: Duration) -> Duration {
    margin(per_move) / 5
}

/// The end of a search that takes `percent` of the time until `play_by`, but at least `min`.
pub fn share_end(now: Instant, play_by: Instant, percent: u32, min: Duration) -> Instant {
    now + (play_by.saturating_duration_since(now) * percent / 100).max(min)
}

/// Whether a team should keep waiting rather than move now, from the scores (team 1's point of view)
/// of the two searches at depths 1, 2, 3... Scores swing between odd and even depths, so the last
/// depth both reached is compared. A mate score ends a search early and is exact, so then the last
/// scores are compared. Ties, or a search without a result, mean move.
pub fn should_hold(now: &[i32], wait: &[i32], team: u8) -> bool {
    let (Some(&last_now), Some(&last_wait)) = (now.last(), wait.last()) else { return false };
    let is_mate = |s: i32| s.abs() >= MATE - 200;
    let (n, w) = if is_mate(last_now) || is_mate(last_wait) {
        (last_now, last_wait)
    } else {
        let depth = now.len().min(wait.len());
        (now[depth - 1], wait[depth - 1])
    };
    if team == 1 { w > n } else { w < n }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn clocks_run_per_board_and_pause() {
        let t = Instant::now();
        let mut c = Clock::new(10 * S);
        assert_eq!(c.expired(t + 99 * S), None, "not started");
        c.start(t);
        c.restart(1, t + 4 * S);
        assert_eq!((c.left(0, t + 5 * S), c.left(1, t + 5 * S)), (5 * S, 9 * S));
        c.pause(t + 5 * S);
        assert_eq!(c.deadline(0), None);
        c.start(t + 100 * S);
        assert_eq!((c.left(0, t + 100 * S), c.left(1, t + 100 * S)), (5 * S, 9 * S));
        assert_eq!(c.expired(t + 104 * S), None);
        assert_eq!(c.expired(t + 105 * S), Some(0));
        // Both are out: the earlier deadline decides.
        c.restart(0, t + 105 * S);
        assert_eq!(c.expired(t + 200 * S), Some(1));
    }

    #[test]
    fn a_late_pair_of_searches_fits_in_the_margin() {
        for secs in [2, 5, 10, 60] {
            assert!(min_search(secs * S) * 2 < margin(secs * S));
            assert!(margin(secs * S) * 10 <= secs * S);
        }
        assert_eq!(margin(10 * S), S / 2);
    }

    #[test]
    fn share_of_the_time_has_a_floor() {
        let t = Instant::now();
        assert_eq!(share_end(t, t + 10 * S, 30, S), t + 3 * S);
        assert_eq!(share_end(t, t + S, 30, S), t + S);
        assert_eq!(share_end(t + 5 * S, t, 30, S), t + 6 * S, "already late");
    }

    #[test]
    fn hold_only_when_waiting_is_better() {
        assert!(should_hold(&[10, 20], &[10, 30], 1));
        assert!(!should_hold(&[10, 20], &[10, 30], 2));
        assert!(!should_hold(&[20], &[20], 1), "a tie means move");
        assert!(!should_hold(&[10, 20], &[0, 15, 900], 1), "same depth is compared");
        assert!(should_hold(&[10, 20, 30], &[0, MATE - 3], 1), "a mate is exact");
        assert!(!should_hold(&[10], &[], 1));
    }
}
