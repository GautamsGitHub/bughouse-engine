//! A person playing a whole team against the engine: the game, the clocks, the engine's decisions
//! and the JSON that `ui/index.html` draws. Shared by the local server (`src/bin/ui.rs`) and the
//! browser build (`src/web.rs`).
//!
//! There are three formats:
//! - Fixed order: moves follow the engine's ply order without clocks. The engine thinks for a set
//!   time per move, or until you press "Move now".
//! - Alternating: the same without a fixed order. Teams take turns, starting with A-White, and a
//!   turn is one move on each board, the team choosing which comes first.
//! - Timed: every player has N seconds per move, on both boards at once (see `clock`). You may move
//!   on either board whenever your seat there is on move, and the engine does the same.
//!
//! `Session` holds the state and never searches. `Task::decide` searches and never touches the
//! state: it reports through a `Host` and returns what to play.

use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Color, EnPassantMode, Move, Position};

use crate::clock::{margin, min_search, share_end, should_hold, Clock};
use crate::eval::evaluate;
use crate::game::{team_of, Game, SeatOrder, Timing, MATE};
use crate::search::{search_with, Control, Options, TranspositionTable};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Fixed,
    Alternating,
    /// Time per move.
    Timed(Duration),
}

/// One position in the game. `ply` is the move that led here (None for the start).
pub struct Snapshot {
    pub game: Game,
    pub ply: Option<Ply>,
}

pub struct Ply {
    pub board: usize,
    pub color: Color,
    pub uci: String,
    pub san: String,
    /// Time left on the mover's clock (Timed only).
    pub left: Option<Duration>,
}

pub struct DepthInfo {
    pub depth: u32,
    pub seldepth: u32,
    /// Board, UCI and SAN of the best move. None when it would be a hint for the human.
    pub best: Option<(usize, String, String)>,
    /// Team 1's point of view.
    pub score: i32,
    pub ms: u128,
    pub nodes: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Idle,
    Thinking,
    /// Has a move ready but prefers the human to move first.
    Holding,
    /// Its only seat on move has no legal move and waits for a piece.
    Stuck,
    /// Searching on the human's time.
    Pondering,
}

pub struct Session {
    /// Team the human plays (1 = A-White + B-Black, 2 = B-White + A-Black).
    pub team: u8,
    /// The fixed order's seats.
    pub order: SeatOrder,
    pub snaps: Vec<Snapshot>,
    /// Set in the Timed format only.
    pub clock: Option<Clock>,
    /// Untimed: how long the engine thinks per move. None: until "Move now".
    pub think: Option<Duration>,
    /// The board whose player ran out of time.
    pub flagged: Option<usize>,
    /// Bumped on every change of position or clock, so a stale search cannot act on the new one.
    pub generation: u64,
    /// The human asked for a move at once.
    pub move_now: bool,
    /// Stops the running search, if any.
    pub stop: Arc<AtomicBool>,
    pub status: Status,
    /// When the current search began.
    pub since: Instant,
    pub history: Vec<DepthInfo>,
    /// Clear the hash table before the next search.
    pub new_table: bool,
    pub message: String,
}

impl Session {
    pub fn game(&self) -> &Game {
        &self.snaps.last().unwrap().game
    }

    pub fn over(&self) -> bool {
        self.game().result.is_some() || self.flagged.is_some()
    }

    /// Whether `team` is on move on `board` and may play there now.
    pub fn may_move(&self, team: u8, board: usize) -> bool {
        let g = self.game();
        !self.over()
            && match &self.clock {
                Some(clock) => clock.running() && g.pending(board).1 == team && !g.is_stuck(board),
                None => self.on_turn(board) && g.pending(board).1 == team && !g.is_stuck(board),
            }
    }

    /// Whether the side to move on `board` is on move in the game: both boards when Timed, those
    /// where the team on turn has yet to move when Alternating, one in a fixed order.
    fn on_turn(&self, board: usize) -> bool {
        let g = self.game();
        match (g.timing, &self.clock) {
            (Timing::Delay, Some(_)) => true,
            (Timing::Delay, None) => g.pending(board).1 == g.team_to_move(),
            (Timing::Ordered(_), _) => g.seat_to_move().0 == board,
        }
    }

    pub fn engine_may_move(&self) -> bool {
        (0..2).any(|b| self.may_move(3 - self.team, b))
    }

    /// Call after any change of position or clock: stops the search, whose result is now out of date.
    pub fn bump(&mut self) {
        self.generation += 1;
        self.move_now = false;
        self.stop.store(true, Ordering::Relaxed);
        self.history.clear();
        self.since = Instant::now();
        self.status = if self.engine_may_move() { Status::Thinking } else { Status::Idle };
    }

    /// Plays a legal move on `board`.
    pub fn add_move(&mut self, board: usize, m: Move) {
        let g = self.game();
        let color = g.boards[board].turn();
        let timing = g.timing;
        let mut next = g.play_real(board, m).expect("the move was legal");
        if self.clock.is_none() {
            // Nobody can wait: a player whom the partner cannot help this turn has lost.
            next.result = next.model_result();
        }
        let mut san = SanPlus::from_move(g.boards[board].clone(), m).to_string();
        if timing == Timing::Delay && next.result.is_none() {
            // The player may still be given a piece to block with.
            san = san.replace('#', "+");
        }
        let uci = m.to_uci(CastlingMode::Standard).to_string();
        let now = Instant::now();
        let left = self.clock.as_ref().map(|c| c.left(board, now));
        if let Some(clock) = &mut self.clock {
            clock.restart(board, now);
        }
        self.snaps.push(Snapshot { game: next, ply: Some(Ply { board, color, uci, san, left }) });
    }

    /// An untimed game, the human playing team 1.
    pub fn new(order: SeatOrder) -> Session {
        Session {
            team: 1,
            order,
            snaps: vec![Snapshot { game: Game::start_with(order), ply: None }],
            clock: None,
            think: None,
            flagged: None,
            generation: 0,
            move_now: false,
            stop: Arc::new(AtomicBool::new(false)),
            status: Status::Idle,
            since: Instant::now(),
            history: Vec::new(),
            new_table: false,
            message: String::new(),
        }
    }

    /// Ends the game if a clock has run out. Call before every access, so that nothing can be
    /// played after a deadline.
    pub fn check_clock(&mut self) {
        if self.over() {
            return;
        }
        if let Some(board) = self.clock.as_ref().and_then(|c| c.expired(Instant::now())) {
            self.flagged = Some(board);
            self.bump();
        }
    }

    /// Carries out a request of the page, such as `/move?board=0&uci=e2e4`. False if there is no
    /// such request.
    pub fn request(&mut self, target: &str) -> bool {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let param = |name: &str| {
            query.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == name).then(|| v.replace("%40", "@"))
            })
        };
        let seconds = |name: &str| param(name).and_then(|s| s.parse().ok()).map(|n: u64| Duration::from_secs(n.min(600)));
        self.check_clock();
        match path {
            "/state" => {}
            "/new" => {
                let team = if param("team").as_deref() == Some("2") { 2 } else { 1 };
                let format = match (seconds("delay"), param("format").as_deref()) {
                    (Some(d), _) => Format::Timed(d.max(Duration::from_secs(1))),
                    (None, Some("alternating")) => Format::Alternating,
                    _ => Format::Fixed,
                };
                self.new_game(team, format);
            }
            "/move" => {
                if let Some(m) = param("uci") {
                    self.user_move(&m, param("board").and_then(|b| b.parse().ok()));
                }
            }
            "/go" => self.move_now(),
            "/undo" => self.undo(),
            "/start" => self.set_running(true),
            "/pause" => self.set_running(false),
            // From the engine's next search on. 0 or nothing: until "Move now".
            "/think" => self.think = seconds("seconds").filter(|d| !d.is_zero()),
            _ => return false,
        }
        true
    }

    pub fn new_game(&mut self, team: u8, format: Format) {
        self.team = team;
        let timing = if format == Format::Fixed { Timing::Ordered(self.order) } else { Timing::Delay };
        self.snaps = vec![Snapshot { game: Game::start_timed(timing), ply: None }];
        self.clock = if let Format::Timed(per_move) = format { Some(Clock::new(per_move)) } else { None };
        self.flagged = None;
        self.new_table = true;
        self.message.clear();
        self.bump();
    }

    /// Starts, resumes or pauses the clocks.
    pub fn set_running(&mut self, run: bool) {
        if self.over() {
            return;
        }
        let Some(clock) = &mut self.clock else { return };
        if clock.running() == run {
            return;
        }
        if run { clock.start(Instant::now()) } else { clock.pause(Instant::now()) }
        self.message.clear();
        self.bump();
    }

    pub fn format(&self) -> Format {
        match (self.game().timing, &self.clock) {
            (Timing::Ordered(_), _) => Format::Fixed,
            (Timing::Delay, None) => Format::Alternating,
            (Timing::Delay, Some(clock)) => Format::Timed(clock.per_move),
        }
    }

    /// `board` may be left out in the fixed order, where only one board is on move.
    fn user_move(&mut self, text: &str, board: Option<usize>) {
        self.message.clear();
        let board = board.filter(|&b| b < 2).unwrap_or(self.game().seat_to_move().0);
        if !self.may_move(self.team, board) {
            self.message = "Not your turn.".into();
            return;
        }
        let position = &self.game().boards[board];
        let m = UciMove::from_str(text).ok().and_then(|u| u.to_move(position).ok());
        match m {
            Some(m) if position.legal_moves().contains(&m) => {
                self.add_move(board, m);
                self.bump();
            }
            _ => self.message = format!("Illegal move {text}."),
        }
    }

    /// "Move now": stops the search. Whoever runs the engine then plays what it has.
    fn move_now(&mut self) {
        if self.engine_may_move() {
            self.message.clear();
            self.move_now = true;
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Takes back to the last position before your most recent move. Not in the Timed format.
    fn undo(&mut self) {
        if self.clock.is_some() {
            return;
        }
        let cur = self.snaps.len() - 1;
        let target = (0..cur).rev().find(|&i| self.snaps[i].game.team_to_move() == self.team).unwrap_or(0);
        self.snaps.truncate(target + 1);
        self.message.clear();
        self.bump();
    }

    /// The engine starts a search, or starts waiting.
    pub fn begin(&mut self, status: Status) {
        self.status = status;
        self.since = Instant::now();
        self.history.clear();
    }

    /// Plays the engine's moves.
    pub fn play(&mut self, moves: &[(usize, Move)]) {
        for &(board, m) in moves {
            self.add_move(board, m);
        }
        self.message.clear();
        self.bump();
    }

    /// What the engine should work on now, if anything: its turn, or running clocks.
    pub fn task(&self) -> Option<Task> {
        let live = self.clock.as_ref().map_or(self.engine_may_move(), |c| c.running() && !self.over());
        live.then(|| Task {
            game: self.game().clone(),
            generation: self.generation,
            team: 3 - self.team,
            clock: self.clock.clone(),
            think: self.think,
            ponder: true,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Engine decisions

/// A position for the engine to work on.
pub struct Task {
    pub game: Game,
    pub generation: u64,
    /// The engine's team.
    pub team: u8,
    pub clock: Option<Clock>,
    pub think: Option<Duration>,
    /// Search on the human's time, to warm the hash table.
    pub ponder: bool,
}

/// Where a running task reports to.
pub trait Host {
    /// A search begins, or the engine starts waiting. Returns the flag that stops the search and
    /// whether to hurry ("Move now"). None if the position has changed.
    fn begin(&self, status: Status) -> Option<(Arc<AtomicBool>, bool)>;
    /// One more depth is complete. `ready` is what to play if told to move now; it is empty while
    /// searching on the human's turn.
    fn report(&self, info: DepthInfo, ready: &[(usize, Move)]);
    /// Whether to hurry. None if the position has changed.
    fn hurry(&self) -> Option<bool>;
}

/// What the engine does with a position. "Move now" cuts any waiting short.
pub enum Decision {
    /// Nothing until the position changes.
    Wait,
    /// Play these moves, now or at the given time.
    Play(Vec<(usize, Move)>, Option<Instant>),
    /// Play these moves on "Move now".
    PlayOnRequest(Vec<(usize, Move)>),
}

/// Outcome of one search.
struct Found {
    best: Option<(usize, Move)>,
    /// Score at each completed depth, team 1's point of view.
    scores: Vec<i32>,
}

/// What a task is decided with.
pub struct Engine<'a, H: Host> {
    pub tt: &'a TranspositionTable,
    pub threads: usize,
    pub host: &'a H,
}

impl Task {
    fn min_search(&self) -> Duration {
        self.clock.as_ref().map_or(Duration::from_millis(100), |c| min_search(c.per_move))
    }

    /// When the engine must have moved on `board`.
    fn play_by(&self, board: usize) -> Instant {
        let clock = self.clock.as_ref().expect("a Timed game");
        clock.deadline(board).expect("the clocks are running") - margin(clock.per_move)
    }
}

impl<H: Host> Engine<'_, H> {
    /// Searches until the engine knows what to do. None if the position changed meanwhile.
    pub fn decide(&self, task: &Task) -> Option<Decision> {
        if task.clock.is_none() {
            return self.untimed_move(task);
        }
        let mine: Vec<usize> = (0..2).filter(|&b| task.game.pending(b).1 == task.team).collect();
        match mine[..] {
            [] => self.wait_for_human(task, Status::Pondering),
            [board] => self.move_or_hold(task, board),
            _ => self.play_pair(task),
        }
    }

    fn untimed_move(&self, task: &Task) -> Option<Decision> {
        let end = task.think.map(|d| Instant::now() + d);
        let found = self.think(task, &task.game, &[], end, Status::Thinking)?;
        let g = &task.game;
        // Without a finished search: any move, or one that helps a stuck partner on board B.
        let best = found
            .best
            .or_else(|| g.legal_moves().first().map(|m| (g.seat_to_move().0, *m)))
            .or_else(|| g.swap_moves().first().map(|m| (0, *m)))?;
        Some(if end.is_some() { Decision::Play(vec![best], None) } else { Decision::PlayOnRequest(vec![best]) })
    }

    /// The engine cannot move: search the human's turn to warm the hash table.
    fn wait_for_human(&self, task: &Task, status: Status) -> Option<Decision> {
        if task.ponder {
            let human_turn = task.game.with_team_on_turn(3 - task.team);
            self.think(task, human_turn.as_ref().unwrap_or(&task.game), &[], None, status)?;
        } else if status != Status::Pondering {
            self.host.begin(status)?;
        }
        Some(Decision::Wait)
    }

    /// The engine is on move on both boards, so no opponent can move and thinking costs nothing.
    /// Finds both moves first, then plays them back to back.
    fn play_pair(&self, task: &Task) -> Option<Decision> {
        let g = &task.game;
        let stuck = [g.is_stuck(0), g.is_stuck(1)];
        if stuck == [true, true] {
            return self.wait_for_human(task, Status::Stuck);
        }
        let play_by = task.play_by(0).min(task.play_by(1));
        // A stuck partner needs its time to receive a piece, so move sooner then.
        let percent = if stuck[0] || stuck[1] { 25 } else { 80 };
        let end = share_end(Instant::now(), play_by, percent, task.min_search());
        let first = self.think(task, g, &[], Some(end), Status::Thinking)?.best;
        let first = first.or_else(|| self.try_each_move(task, usize::from(stuck[0]), end))?;

        let mut moves = vec![first];
        let next = g.play_on(first.0, first.1)?;
        let other = 1 - first.0;
        if next.result.is_none() && !next.is_stuck(other) {
            let end = share_end(Instant::now(), play_by, 100, task.min_search());
            let second = self.think(task, &next, &moves, Some(end), Status::Thinking)?.best;
            moves.push(second.or_else(|| Some((other, *next.boards[other].legal_moves().first()?)))?);
        }
        Some(Decision::Play(moves, None))
    }

    /// Picks a move on `board` by a short search after each one. For positions where the search has
    /// no move to offer: it counts a stuck partner as lost, but the clocks have not run out yet.
    fn try_each_move(&self, task: &Task, board: usize, end: Instant) -> Option<(usize, Move)> {
        let moves = task.game.boards[board].legal_moves();
        let share = end.saturating_duration_since(Instant::now()) / moves.len().max(1) as u32;
        let stop = AtomicBool::new(false);
        let score = |m: Move| {
            let Some(next) = task.game.play_on(board, m) else { return -MATE };
            let score = next.result.unwrap_or_else(|| {
                let control = Control { stop: &stop, deadline: Some(Instant::now() + share), eval: &evaluate };
                let reply = next.with_team_on_turn(3 - task.team).unwrap_or(next);
                let r = search_with(&reply, 3, 1, &control, Options::default(), self.tt, |_| {});
                if r.best.is_some() { r.score } else { evaluate(&reply) }
            });
            team_score(score, task.team)
        };
        moves.iter().copied().max_by_key(|&m| score(m)).map(|m| (board, m))
    }

    /// Each team is on move on one board. Compares moving now with letting the human move first.
    fn move_or_hold(&self, task: &Task, board: usize) -> Option<Decision> {
        let g = &task.game;
        if g.is_stuck(board) {
            return self.wait_for_human(task, Status::Stuck);
        }
        let play_by = task.play_by(board);
        let engine_turn = g.with_team_on_turn(task.team)?;
        let end = share_end(Instant::now(), play_by, 30, task.min_search());
        let now = self.think(task, &engine_turn, &[], Some(end), Status::Thinking)?;
        let mut best = now.best;
        let mut at = None;

        if Instant::now() < play_by && !self.host.hurry()? {
            let human_board = 1 - board;
            let wait_scores = if g.is_stuck(human_board) {
                // The human can only wait for a piece, and loses if none comes in time.
                vec![if task.team == 1 { MATE } else { -MATE }]
            } else {
                let human_turn = g.with_team_on_turn(3 - task.team)?;
                let end = share_end(Instant::now(), play_by, 45, task.min_search());
                self.think(task, &human_turn, &[], Some(end), Status::Thinking)?.scores
            };
            if should_hold(&now.scores, &wait_scores, task.team) {
                // Keep improving the move that will be played if the human does not move.
                best = self.think(task, &engine_turn, &[], Some(play_by), Status::Holding)?.best.or(best);
                at = Some(play_by);
            }
        }
        let best = best.or_else(|| Some((board, *g.boards[board].legal_moves().first()?)))?;
        Some(Decision::Play(vec![best], at))
    }

    /// Searches `game`, reached by playing `before`, until `end` or a deadline, or until stopped.
    /// None if the task is out of date.
    fn think(&self, task: &Task, game: &Game, before: &[(usize, Move)], end: Option<Instant>, status: Status) -> Option<Found> {
        let started = Instant::now();
        let (stop, hurry) = self.host.begin(status)?;
        // Never search past the end of the game, nor for long once told to move.
        let clocks = (0..2).filter_map(|b| task.clock.as_ref()?.deadline(b));
        let hurry = hurry.then(|| started + task.min_search());
        let deadline = end.into_iter().chain(clocks).chain(hurry).min();
        let engine_turn = game.team_to_move() == task.team;
        let control = Control { stop: &stop, deadline, eval: &evaluate };
        let mut scores = Vec::new();
        let result = search_with(game, 64, self.threads, &control, Options::default(), self.tt, |r| {
            let Some(m) = r.best else { return };
            scores.push(r.score);
            let best = engine_turn.then(|| {
                let san = SanPlus::from_move(game.boards[r.best_board].clone(), m).to_string();
                (r.best_board, m.to_uci(CastlingMode::Standard).to_string(), san)
            });
            let ready = if engine_turn { [before, &[(r.best_board, m)]].concat() } else { Vec::new() };
            let info = DepthInfo {
                depth: r.depth,
                seldepth: r.seldepth,
                best,
                score: r.score,
                ms: started.elapsed().as_millis(),
                nodes: r.nodes,
            };
            self.host.report(info, &ready);
        });
        self.host.hurry()?;
        Some(Found { best: result.best.map(|m| (result.best_board, m)), scores })
    }
}

// ---------------------------------------------------------------------------------------------
// JSON

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn team_score(score: i32, team: u8) -> i32 {
    if team == 1 { score } else { -score }
}

/// Score text from `team`'s point of view: "+1.25" or "#3" / "#-3" (mate in moves of that board pair).
fn score_text(score: i32, team: u8) -> String {
    let s = team_score(score, team);
    if s.abs() >= MATE - 200 {
        let plies = MATE - s.abs();
        format!("#{}{}", if s < 0 { "-" } else { "" }, (plies + 1) / 2)
    } else {
        format!("{:+.2}", s as f64 / 100.0)
    }
}

/// Stability of the engine's choice over completed depths:
/// streak = trailing depths with the same best move; swing = score range over the last 3 depths.
fn stability(h: &[DepthInfo]) -> (u32, i32, u32, &'static str) {
    let Some(last) = h.last() else { return (0, 0, 0, "waiting") };
    let streak = h.iter().rev().take_while(|d| d.best == last.best).count() as u32;
    let recent: Vec<i32> = h.iter().rev().take(3).map(|d| d.score.clamp(-2000, 2000)).collect();
    let swing = recent.iter().max().unwrap() - recent.iter().min().unwrap();
    let mate = last.score.abs() >= MATE - 200;
    let streak_part = (streak.min(5) as f64) / 5.0;
    let swing_part = 1.0 - (swing.min(200) as f64) / 200.0;
    let mut value = ((0.6 * streak_part + 0.4 * swing_part) * 100.0).round() as u32;
    if h.len() < 3 {
        value = value.min(40);
    }
    if mate && streak >= 2 {
        value = value.max(90);
    }
    let label = match value {
        75.. => "stable",
        45..=74 => "settling",
        _ => "unstable",
    };
    (streak, swing, value, label)
}

fn color_name(color: Color) -> &'static str {
    if color == Color::White { "white" } else { "black" }
}

pub fn result_text(st: &Session) -> Option<String> {
    let g = st.game();
    let wins = |team: u8| if team == st.team { "You win" } else { "Engine wins" };
    if let Some(board) = st.flagged {
        let winner = 3 - g.pending(board).1;
        return Some(match (g.is_stuck(board), g.boards[board].is_check()) {
            (true, true) => format!("{}: checkmate, no blocking piece in time", wins(winner)),
            (true, false) => format!("{}: no legal move, and no piece came in time", wins(winner)),
            _ => format!("{} on time", wins(winner)),
        });
    }
    match g.result {
        None if g.timing != Timing::Delay && g.legal_moves().is_empty() => {
            Some("No legal moves for the side to move.".into())
        }
        None => None,
        Some(0) => Some("Draw (stalemate)".into()),
        Some(r) if g.timing == Timing::Delay => {
            // Name the board that lost: both players may be mated.
            let (winner, loser) = if r > 0 { (1, 2) } else { (2, 1) };
            let board = (0..2).find(|&b| g.pending(b).1 == loser && g.is_stuck(b));
            Some(board.map_or(wins(winner).into(), |b| {
                let why = if g.boards[b].is_check() { "checkmate" } else { "no legal move" };
                format!("{}: {why} on board {}", wins(winner), ["A", "B"][b])
            }))
        }
        Some(r) => Some(wins(if r > 0 { 1 } else { 2 }).into()),
    }
}

pub fn state_json(st: &Session) -> String {
    let g = st.game();
    let now = Instant::now();
    let mut boards = Vec::new();
    for i in 0..2 {
        let fen = Fen::from_position(&g.boards[i], EnPassantMode::Legal).to_string();
        let last = st.snaps.iter().rev().find_map(|s| s.ply.as_ref().filter(|p| p.board == i)).map(|p| p.uci.clone());
        let legal: Vec<String> = if st.may_move(st.team, i) {
            g.boards[i].legal_moves().iter().map(|m| format!("\"{}\"", m.to_uci(CastlingMode::Standard))).collect()
        } else {
            Vec::new()
        };
        let on_move = !st.over() && st.on_turn(i);
        boards.push(format!(
            "{{\"fen\":\"{}\",\"check\":{},\"last\":{},\"color\":\"{}\",\"onMove\":{},\"stuck\":{},\"left\":{},\"legal\":[{}]}}",
            esc(&fen),
            g.boards[i].is_check(),
            last.map_or("null".into(), |u| format!("\"{u}\"")),
            color_name(g.boards[i].turn()),
            on_move,
            g.timing == Timing::Delay && on_move && g.is_stuck(i),
            st.clock.as_ref().map_or("null".into(), |c| c.left(i, now).as_millis().to_string()),
            legal.join(",")
        ));
    }

    let log: Vec<String> = st
        .snaps
        .iter()
        .filter_map(|s| s.ply.as_ref())
        .map(|p| {
            let seat = match (p.board, p.color) {
                (0, Color::White) => "A",
                (1, Color::White) => "B",
                (1, Color::Black) => "b",
                _ => "a",
            };
            format!(
                "{{\"seat\":\"{seat}\",\"you\":{},\"san\":\"{}\",\"uci\":\"{}\",\"left\":{}}}",
                team_of(p.board, p.color) == st.team,
                esc(&p.san),
                p.uci,
                p.left.map_or("null".into(), |d| d.as_millis().to_string())
            )
        })
        .collect();

    let history: Vec<String> = st
        .history
        .iter()
        .map(|d| {
            let (board, uci, san) = match &d.best {
                Some((b, uci, san)) => (b.to_string(), uci.as_str(), san.as_str()),
                None => ("null".into(), "", ""),
            };
            format!(
                "{{\"depth\":{},\"seldepth\":{},\"board\":{board},\"best\":\"{uci}\",\"san\":\"{}\",\"score\":\"{}\",\"ms\":{},\"nodes\":{}}}",
                d.depth,
                d.seldepth,
                esc(san),
                score_text(d.score, st.team),
                d.ms,
                d.nodes
            )
        })
        .collect();
    let (streak, swing, value, label) = stability(&st.history);
    let status = match st.status {
        _ if st.over() => "idle",
        Status::Idle => "idle",
        Status::Thinking => "thinking",
        Status::Holding => "holding",
        Status::Stuck => "stuck",
        Status::Pondering => "pondering",
    };
    let delay = st.clock.as_ref().map_or("null".into(), |c| {
        format!(
            "{{\"seconds\":{},\"running\":{},\"started\":{}}}",
            c.per_move.as_secs(),
            c.running(),
            c.running() || st.snaps.len() > 1 || c.left(0, now) < c.per_move
        )
    });

    let format = match st.format() {
        Format::Fixed => "fixed",
        Format::Alternating => "alternating",
        Format::Timed(_) => "timed",
    };

    format!(
        "{{\"team\":{},\"format\":\"{format}\",\"think\":{},\"seats\":[{}],\"delay\":{delay},\"boards\":[{}],\"log\":[{}],\"result\":{},\"message\":\"{}\",\
\"engine\":{{\"status\":\"{status}\",\"canMove\":{},\"elapsedMs\":{},\"history\":[{}],\"stability\":{{\"streak\":{},\"swing\":{},\"value\":{},\"label\":\"{}\"}}}}}}",
        st.team,
        st.think.map_or("null".into(), |d| d.as_millis().to_string()),
        g.order.seats()
            .iter()
            .map(|&(b, c)| format!("[{b},\"{}\"]", color_name(c)))
            .collect::<Vec<_>>()
            .join(","),
        boards.join(","),
        log.join(","),
        result_text(st).map_or("null".into(), |r| format!("\"{}\"", esc(&r))),
        esc(&st.message),
        st.engine_may_move(),
        st.since.elapsed().as_millis(),
        history.join(","),
        streak,
        swing,
        value,
        label
    )
}
