//! The browser build: the engine and `session` as WebAssembly, without a server. Two instances run,
//! wired together by `web/backend.js`:
//! - The page's instance holds the `Session` and answers the page's requests (`page_*`).
//! - A Web Worker's instance runs one `Task` at a time (`engine_run`) and posts lines of text back,
//!   which the page's instance reads in `page_event`.
//!
//! A search blocks its worker, so nothing can reach it there: it ends at its deadline, or the page
//! terminates the worker and starts another. For the same reason the engine does not ponder here:
//! the hash table that pondering warms would be lost with the worker.
//!
//! Text goes in through `input` and comes out through `output_len` and the returned pointer.

use std::cell::{OnceCell, RefCell};
use std::str::{FromStr, SplitWhitespace};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Move};

use crate::clock::Clock;
use crate::game::{Game, SeatOrder, Timing};
use crate::search::TranspositionTable;
use crate::session::{state_json, Decision, DepthInfo, Engine, Host, Session, Status, Task};

const HASH_MB: usize = 32;

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Sends a line of text from the worker to the page.
    fn post(text: *const u8, len: usize);
}

struct Page {
    session: Session,
    /// What the engine would play if told to move now.
    ready: Vec<(usize, Move)>,
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
    static PAGE: RefCell<Page> =
        RefCell::new(Page { session: Session::new(SeatOrder::default()), ready: Vec::new() });
    static TABLE: OnceCell<TranspositionTable> = const { OnceCell::new() };
}

/// Makes room for `len` bytes of input. Write UTF-8 there, then call a function that reads it.
#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|input| {
        input.clear();
        input.resize(len, 0);
        input.as_mut_ptr()
    })
}

fn take_input() -> String {
    String::from_utf8(INPUT.take()).unwrap_or_default()
}

fn output(text: String) -> *const u8 {
    OUTPUT.with_borrow_mut(|out| {
        *out = text;
        out.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn output_len() -> usize {
    OUTPUT.with_borrow(String::len)
}

// ---------------------------------------------------------------------------------------------
// The page's instance

/// Input: a request such as `/move?board=0&uci=e2e4`. Output: the state as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn page_request() -> *const u8 {
    let target = take_input();
    PAGE.with_borrow_mut(|page| {
        let generation = page.session.generation;
        page.session.request(&target);
        if page.session.generation != generation {
            page.ready.clear();
        }
        page.move_if_told();
        output(state_json(&page.session))
    })
}

/// Changes whenever the engine's task does.
#[unsafe(no_mangle)]
pub extern "C" fn page_generation() -> u32 {
    PAGE.with_borrow(|page| page.session.generation as u32)
}

/// Output: the task for `engine_run`, empty if the engine has nothing to do.
#[unsafe(no_mangle)]
pub extern "C" fn page_task() -> *const u8 {
    PAGE.with_borrow(|page| {
        let st = &page.session;
        output(st.task().map_or(String::new(), |task| {
            let now = Instant::now();
            let ms = |d: Option<Duration>| d.map_or(0, |d| d.as_millis());
            let clock = task.clock.as_ref();
            let mut text = format!(
                "{} {} {} {} {}",
                task.team,
                ms(clock.map(|c| c.per_move)),
                ms(clock.map(|c| c.left(0, now))),
                ms(clock.map(|c| c.left(1, now))),
                ms(task.think)
            );
            for ply in st.snaps.iter().filter_map(|s| s.ply.as_ref()) {
                text += &format!(" {}:{}", ply.board, ply.uci);
            }
            text
        }))
    })
}

/// Input: a line posted by the worker for the current generation, or `play` and its moves.
#[unsafe(no_mangle)]
pub extern "C" fn page_event() {
    let line = take_input();
    PAGE.with_borrow_mut(|page| {
        page.session.check_clock();
        // Out of time meanwhile: the line is for a finished game.
        if !page.session.over() {
            page.event(&line);
        }
        page.move_if_told();
    });
}

impl Page {
    /// None if the line is malformed.
    fn event(&mut self, line: &str) -> Option<()> {
        let mut words = line.split_whitespace();
        match words.next()? {
            "begin" => {
                self.session.begin(match words.next()? {
                    "holding" => Status::Holding,
                    "stuck" => Status::Stuck,
                    _ => Status::Thinking,
                });
            }
            "depth" => {
                let mut info = DepthInfo {
                    depth: words.next()?.parse().ok()?,
                    seldepth: words.next()?.parse().ok()?,
                    score: words.next()?.parse().ok()?,
                    ms: words.next()?.parse().ok()?,
                    nodes: words.next()?.parse().ok()?,
                    best: None,
                };
                if let Some(board) = words.next() {
                    info.best = Some((board.parse().ok()?, words.next()?.into(), words.next()?.into()));
                }
                self.session.history.push(info);
            }
            "ready" => self.ready = parse_moves(self.session.game(), words)?.0,
            "play" => {
                let moves = parse_moves(self.session.game(), words)?.0;
                self.session.play(&moves);
                self.ready.clear();
            }
            _ => return None,
        }
        Some(())
    }

    /// "Move now" plays what is ready, or the first move that becomes ready.
    fn move_if_told(&mut self) {
        if self.session.move_now && !self.ready.is_empty() {
            self.session.play(&std::mem::take(&mut self.ready));
        }
    }
}

/// Reads moves such as `0:e2e4 1:N@f3`, played one after the other, and the position they lead to.
fn parse_moves(game: &Game, words: SplitWhitespace) -> Option<(Vec<(usize, Move)>, Game)> {
    let mut game = game.clone();
    let mut moves = Vec::new();
    for word in words {
        let (board, uci) = word.split_once(':')?;
        let board = board.parse().ok().filter(|&b| b < 2)?;
        let m = UciMove::from_str(uci).ok()?.to_move(&game.boards[board]).ok()?;
        game = game.play_real(board, m)?;
        moves.push((board, m));
    }
    Some((moves, game))
}

fn moves_text(moves: &[(usize, Move)]) -> String {
    moves.iter().map(|(b, m)| format!(" {b}:{}", m.to_uci(CastlingMode::Standard))).collect()
}

// ---------------------------------------------------------------------------------------------
// The worker's instance

fn send(text: &str) {
    // SAFETY: the host only reads the text during the call.
    unsafe { post(text.as_ptr(), text.len()) }
}

/// Allocates the hash table ahead of the first task.
#[unsafe(no_mangle)]
pub extern "C" fn engine_init() {
    TABLE.with(|t| {
        t.get_or_init(|| TranspositionTable::new(HASH_MB));
    });
}

/// Input: a task from `page_task`, written `age_ms` ago. Posts `begin`, `depth` and `ready` lines
/// while searching, then what to do: `decide <when> <moves>`, where `when` is a delay in ms or
/// `request` ("Move now"). Nothing is decided if there is no move to play.
#[unsafe(no_mangle)]
pub extern "C" fn engine_run(age_ms: u32) {
    engine_init();
    let Some(task) = parse_task(&take_input(), Duration::from_millis(age_ms.into())) else { return };
    let decision = TABLE.with(|t| Engine { tt: t.get().unwrap(), threads: 1, host: &Posting }.decide(&task));
    match decision {
        None | Some(Decision::Wait) => {}
        Some(Decision::Play(moves, at)) => {
            let wait = at.map_or(0, |at| at.saturating_duration_since(Instant::now()).as_millis());
            send(&format!("decide {wait}{}", moves_text(&moves)));
        }
        Some(Decision::PlayOnRequest(moves)) => send(&format!("decide request{}", moves_text(&moves))),
    }
}

fn parse_task(text: &str, age: Duration) -> Option<Task> {
    let mut words = text.split_whitespace();
    let team = words.next()?.parse().ok()?;
    let mut ms = || Some(Duration::from_millis(words.next()?.parse().ok()?));
    let (per_move, left, think) = (ms()?, [ms()?, ms()?], ms()?);
    let delay = !per_move.is_zero();
    let clock = delay.then(|| Clock::running_with(per_move, left.map(|d| d.saturating_sub(age)), Instant::now()));
    let timing = if delay { Timing::Delay } else { Timing::Ordered(SeatOrder::default()) };
    let (_, game) = parse_moves(&Game::start_timed(timing), words)?;
    Some(Task { game, generation: 0, team, clock, think: Some(think).filter(|d| !d.is_zero()), ponder: false })
}

struct Posting;

impl Host for Posting {
    fn begin(&self, status: Status) -> Option<(Arc<AtomicBool>, bool)> {
        send(match status {
            Status::Holding => "begin holding",
            Status::Stuck => "begin stuck",
            _ => "begin thinking",
        });
        Some((Arc::new(AtomicBool::new(false)), false))
    }

    fn report(&self, info: DepthInfo, ready: &[(usize, Move)]) {
        let best = info.best.map_or(String::new(), |(board, uci, san)| format!(" {board} {uci} {san}"));
        send(&format!("depth {} {} {} {} {}{best}", info.depth, info.seldepth, info.score, info.ms, info.nodes));
        if !ready.is_empty() {
            send(&format!("ready{}", moves_text(ready)));
        }
    }

    fn hurry(&self) -> Option<bool> {
        Some(false)
    }
}
