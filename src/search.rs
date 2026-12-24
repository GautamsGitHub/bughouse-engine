//! Iterative-deepening team minimax with alpha-beta, a shared transposition table, killer moves,
//! a history heuristic and capture quiescence.
//!
//! Team 1 maximises and team 2 minimises. In the default seat order (SYM: A-White, B-White,
//! A-Black, B-Black) a team often moves twice in a row, so this is plain minimax over teams
//! rather than negamax: each node maximises or minimises by its own team, never by ply parity. Every score, bound
//! and window in this file is from team 1's point of view.
//!
//! Parallelism is at the root only: threads share one atomic bound and take root moves from a
//! shared counter. The best move and its score are shared under a mutex. The transposition table
//! is shared by all threads with lockless entries; killers and history are per thread.
//!
//! Quiescence (see `QMode`) searches captures with a stand-pat: the side to move's team may stop at
//! the static score, so at a team 1 node it raises alpha and at a team 2 node it lowers beta.
//! `QMode::Pass` refines this for handovers between boards; the old capture-only search without
//! stand-pat (`QMode::Forced`) is kept for comparison.
//!
//! Under `Timing::Delay` the search follows the `sym` order (board B first in each turn) and adds
//! swaps: board A's capture first, so that B can drop the captured piece. Their children allow
//! only that drop (`Game::fed`), because every other pair of moves is reached in the usual order
//! as well. See `Timing` and `Game::swap_moves`.
//!
//! There is deliberately no null-move or futility pruning: passing is not free in bughouse (the
//! partner board keeps moving and pockets fill up), and quiet moves can change material through
//! drops and handovers. Selectivity comes from graded LMR and late-move pruning of quiet
//! non-checking moves at depth 1-2 (`lmr_grade`, `lmp`).
//! Futility and reverse futility exist as options (`futility`, `rfp`), off by default: reverse
//! futility misses drop tactics, and futility with margins generous enough to keep the tactics
//! saves too little (results/prune-round2.txt).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use shakmaty::variant::Crazyhouse;
use shakmaty::{Move, MoveList, Position, Role};

use crate::game::{Game, Timing, MATE};

const INF: i32 = 1_000_000_000;
const MAX_PLY: i32 = 200;
const QUIESCENCE_PLIES: u32 = 4;
/// Quiescence ply limit in the stand-pat modes, passes included.
const QS_PLIES: u32 = 8;
/// Delta pruning margin on top of twice the victim's value.
const DELTA_MARGIN: i32 = 200;
const LMR_MIN_INDEX: usize = 4;
/// `lmr_grade`: reduction = LMR_BASE + ln(depth) * ln(index) / LMR_DIV, rounded down.
const LMR_BASE: f64 = 0.75;
const LMR_DIV: f64 = 2.25;
/// `lmr_grade`: history above this counts as good (one ply less reduction).
const LMR_GOOD_HISTORY: i32 = 2000;
/// `lmp`: quiet moves from this index on are pruned, by depth (1 and 2; 0 = off at depth 3).
const LMP_COUNT: [u16; 4] = [u16::MAX, 10, 22, 0];
/// `check_ext`: most plies of check extension on one line.
const MAX_CHECK_EXT: u32 = 4;

#[derive(Debug, Clone, Copy)]
pub struct Stopped;

/// Static evaluator: positive is good for team 1.
pub type Evaluator<'a> = &'a (dyn Fn(&Game) -> i32 + Sync);

/// Shared control for one `go`.
pub struct Control<'a> {
    pub stop: &'a AtomicBool,
    pub deadline: Option<Instant>,
    pub eval: Evaluator<'a>,
}

/// Search features that can be switched off, for measurement.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Probe and store the transposition table (cutoffs and TT-move ordering).
    pub tt: bool,
    /// Use the TT score for cutoffs. With this off the table only orders moves.
    pub tt_cutoffs: bool,
    pub killers: bool,
    pub history: bool,
    /// Principal variation search: null-window searches after the first move, re-searched on
    /// fail. Returns the same minimax value as full-window alpha-beta.
    pub pvs: bool,
    /// Order root moves by the previous iteration's subtree sizes.
    pub root_order: bool,
    /// Late move reductions for quiet moves. On by default (about 3x fewer nodes at depth 5, no
    /// strength loss in play). It changes fixed-depth results, so `plain` turns it off.
    pub lmr: bool,
    /// Quiescence variant.
    pub qmode: QMode,
    /// Delta pruning in quiescence (stand-pat modes only): skip a capture that cannot lift the
    /// static score to the bound even counting the piece twice (it also lands in a pocket).
    pub delta: bool,
    /// QMode::Pass only: at a node that must pass, search no captures unless they answer a capture.
    pub qlite: bool,
    /// Stand-pat modes: skip captures that lose material to the first recapture.
    pub qsee: bool,
    /// Stand-pat modes: search all evasions when in check instead of standing pat. On by default.
    pub qevasion: bool,
    /// Report only iterations whose leaves come right after a move by B-White or A-Black, so
    /// the last main-search move is answered by the next seat on its own board (in quiescence).
    /// Under the SKEW order, the other parity leaves A-White's and B-Black's last moves
    /// unanswered for three plies, which biases the search against team 1.
    pub parity: bool,
    /// Stand-pat modes: at a main-search leaf, each board's next seat must get a move (its reply
    /// to the last main-search move on that board) before anyone may stand pat. Until then a seat
    /// passes instead of standing pat; a seat that is not its board's reply only passes (or
    /// recaptures). Under the SKEW order one of the last two main-search moves is always team 1's
    /// and its reply would otherwise sit two or three plies into quiescence.
    pub qreply: bool,
    /// Stand-pat modes: at the first quiescence ply, if not in check, also search non-captures
    /// on the mover's board that give check (drops included) and do not hang the piece on an
    /// undefended square. The other board's seats then pass until the checked seat has replied,
    /// so with `qevasion` the check is answered with full evasions and drop mates are seen. On by
    /// default (results/qchecks.txt).
    pub qchecks: bool,
    /// LMR (with `lmr` on): the reduction grows with depth and move index (a log-log table),
    /// one ply less for killers and moves with good history. Off: one flat ply. On by default
    /// with `lmp` (results/depth-selectivity.txt: 3.6x faster to depth 7, +147 at 60 ms).
    pub lmr_grade: bool,
    /// Late-move pruning: at depth 1-2, when not in check, skip quiet moves that do not give
    /// check (drops included) beyond a move-count threshold. Changes fixed-depth results. On by
    /// default.
    pub lmp: bool,
    /// Order quiet moves that give check (drops included) right after the killers.
    pub check_order: bool,
    /// Check extension sized for the seat order: a checking move's child is searched deep enough
    /// that the checked seat's reply is in the main search. Capped per line.
    pub check_ext: bool,
    /// Stand-pat quiescence, not in check: skip captures whose static exchange evaluation on
    /// that board is negative (a full swap-off, unlike `qsee`'s first-recapture test).
    pub see: bool,
    /// Stand-pat quiescence: probe the TT for cutoffs and a first capture, and store results at
    /// depth 0, at nodes past the first quiescence ply with no reply pending.
    pub qtt: bool,
    /// `lmp` thresholds by depth (index 1-3; 0 means no pruning at that depth). Words lmp1=N,
    /// lmp2=N, lmp3=N.
    pub lmp_count: [u16; 4],
    /// `lmr_grade` divisor (LMR_DIV by default), in hundredths: word lmrdiv=N.
    pub lmr_div: u16,
    /// Futility pruning at depth 1-2, not in check: skip quiet moves that do not give check when
    /// the static score plus a margin (`fut_margin`, by depth) cannot reach the bound of the
    /// side to move's team.
    pub futility: bool,
    /// Futility margins by depth (index 1 and 2): words fut1=N, fut2=N.
    pub fut_margin: [i32; 3],
    /// Reverse futility (static-eval cutoff) at depth 1..=`rfp_depth`, not in check: return the
    /// static score when it beats the bound by `rfp_margin` per ply of depth.
    pub rfp: bool,
    pub rfp_depth: u32,
    pub rfp_margin: i32,
    /// Same-team pairs (SYM/MIX orders): at a node whose mover is on the same team as the
    /// previous mover, alpha-beta cannot cut between the two plies, so the pair branches like one
    /// ply with ~b^2 moves. There, use the tighter `pair_lmp` thresholds and `pair_lmr` extra
    /// plies of reduction. Never applies under SKEW.
    pub pair: bool,
    /// `pair`: LMP thresholds by depth at the second node of a pair (0 = fall back to
    /// `lmp_count`). Words plmp1=N, plmp2=N, plmp3=N.
    pub pair_lmp: [u16; 4],
    /// `pair`: extra plies of LMR at the second node of a pair. Word plmr=N.
    pub pair_lmr: u16,
    /// `pair`: only when the pair's first move was quiet (no capture, promotion or check).
    pub pair_quiet: bool,
}

/// How quiescence treats the side to move's option of not capturing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QMode {
    /// No stand-pat: the side to move must capture if it can; at most `QUIESCENCE_PLIES` plies.
    Forced,
    /// Classic stand-pat: the side to move may stop with the static score.
    StandPat,
    /// Stand-pat, except while the last move on the other board was a capture that its victim
    /// has not yet had the chance to answer. Then "not capturing" is a pass to the next seat, so
    /// the recapture on the other board is still searched.
    Pass,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            tt: true,
            tt_cutoffs: true,
            killers: true,
            history: true,
            pvs: true,
            root_order: true,
            lmr: true,
            qmode: QMode::StandPat,
            delta: true,
            qlite: false,
            qsee: false,
            qevasion: true,
            parity: false,
            qreply: false,
            qchecks: true,
            lmr_grade: true,
            lmp: true,
            check_order: false,
            check_ext: false,
            see: false,
            qtt: false,
            lmp_count: LMP_COUNT,
            lmr_div: (LMR_DIV * 100.0) as u16,
            futility: false,
            fut_margin: [0, 250, 500],
            rfp: false,
            rfp_depth: 2,
            rfp_margin: 300,
            pair: false,
            pair_lmp: [0, 4, 14, 0],
            pair_lmr: 2,
            pair_quiet: false,
        }
    }
}

impl Options {
    /// Plain alpha-beta, as before the TT and ordering heuristics. Keeps the default quiescence.
    pub fn plain() -> Self {
        Options {
            tt: false,
            tt_cutoffs: false,
            killers: false,
            history: false,
            pvs: false,
            root_order: false,
            lmr: false,
            // Quiescence is not an ordering heuristic: keep the default variant.
            qmode: Options::default().qmode,
            delta: Options::default().delta,
            qlite: Options::default().qlite,
            qsee: Options::default().qsee,
            qevasion: Options::default().qevasion,
            parity: Options::default().parity,
            qreply: Options::default().qreply,
            qchecks: Options::default().qchecks,
            lmr_grade: false,
            lmp: false,
            check_order: false,
            check_ext: false,
            see: Options::default().see,
            qtt: false,
            futility: false,
            rfp: false,
            pair: false,
            ..Options::default()
        }
    }

    /// Defaults without anything that changes the fixed-depth minimax value (reductions,
    /// pruning, extensions): what the exactness tests compare with `plain`.
    pub fn exact() -> Self {
        Options { lmr: false, lmr_grade: false, lmp: false, check_ext: false, see: false, qtt: false, futility: false, rfp: false, pair: false, ..Options::default() }
    }

    /// Parse a comma-separated list such as "notr,nopvs" or "plain" on top of the defaults.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut o = Options::default();
        for word in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
            match word {
                "default" | "all" => o = Options::default(),
                "plain" => o = Options::plain(),
                "exact" => o = Options::exact(),
                "tt" => o.tt = true,
                "nott" => o.tt = false,
                "ttcut" => o.tt_cutoffs = true,
                "nottcut" => o.tt_cutoffs = false,
                "killers" => o.killers = true,
                "nokillers" => o.killers = false,
                "history" => o.history = true,
                "nohistory" => o.history = false,
                "pvs" => o.pvs = true,
                "nopvs" => o.pvs = false,
                "rootorder" => o.root_order = true,
                "norootorder" => o.root_order = false,
                "lmr" => o.lmr = true,
                "nolmr" => o.lmr = false,
                "qforced" => o.qmode = QMode::Forced,
                "qsp" => o.qmode = QMode::StandPat,
                "qpass" => o.qmode = QMode::Pass,
                "delta" => o.delta = true,
                "nodelta" => o.delta = false,
                "qlite" => o.qlite = true,
                "noqlite" => o.qlite = false,
                "qsee" => o.qsee = true,
                "noqsee" => o.qsee = false,
                "qevasion" => o.qevasion = true,
                "noqevasion" => o.qevasion = false,
                "parity" => o.parity = true,
                "noparity" => o.parity = false,
                "qreply" => o.qreply = true,
                "noqreply" => o.qreply = false,
                "qchecks" => o.qchecks = true,
                "noqchecks" => o.qchecks = false,
                "lmrgrade" => o.lmr_grade = true,
                "nolmrgrade" => o.lmr_grade = false,
                "lmp" => o.lmp = true,
                "nolmp" => o.lmp = false,
                "checkorder" => o.check_order = true,
                "nocheckorder" => o.check_order = false,
                "checkext" => o.check_ext = true,
                "nocheckext" => o.check_ext = false,
                "see" => o.see = true,
                "nosee" => o.see = false,
                "qtt" => o.qtt = true,
                "noqtt" => o.qtt = false,
                "futility" => o.futility = true,
                "nofutility" => o.futility = false,
                "rfp" => o.rfp = true,
                "norfp" => o.rfp = false,
                "pair" => o.pair = true,
                "nopair" => o.pair = false,
                "pairquiet" => o.pair_quiet = true,
                "nopairquiet" => o.pair_quiet = false,
                other => {
                    let (key, val) = other.split_once('=').ok_or_else(|| format!("unknown search option {other}"))?;
                    let n: i64 = val.parse().map_err(|_| format!("bad number in {other}"))?;
                    match key {
                        "lmp1" => o.lmp_count[1] = n as u16,
                        "lmp2" => o.lmp_count[2] = n as u16,
                        "lmp3" => o.lmp_count[3] = n as u16,
                        "lmrdiv" => o.lmr_div = n as u16,
                        "fut1" => o.fut_margin[1] = n as i32,
                        "fut2" => o.fut_margin[2] = n as i32,
                        "rfpdepth" => o.rfp_depth = n as u32,
                        "rfpmargin" => o.rfp_margin = n as i32,
                        "plmp1" => o.pair_lmp[1] = n as u16,
                        "plmp2" => o.pair_lmp[2] = n as u16,
                        "plmp3" => o.pair_lmp[3] = n as u16,
                        "plmr" => o.pair_lmr = n as u16,
                        _ => return Err(format!("unknown search option {other}")),
                    }
                }
            }
        }
        Ok(o)
    }
}

// ---------------------------------------------------------------------------------------------
// Transposition table

/// Bound type of a stored score, from team 1's point of view at both node types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// True value is exactly the score.
    Exact = 1,
    /// True value is at least the score (search failed high: score >= beta).
    Lower = 2,
    /// True value is at most the score (search failed low: score <= alpha).
    Upper = 3,
}

#[derive(Debug, Clone, Copy)]
pub struct TtEntry {
    pub score: i32,
    pub depth: u8,
    pub bound: Bound,
    /// Encoded move, 0 if none.
    pub mv: u16,
}

struct Slot {
    /// Hash XOR data, so a torn write from another thread fails the key check.
    check: AtomicU64,
    data: AtomicU64,
}

/// Lockless shared transposition table. Buckets of two slots: the first keeps the deepest entry
/// (or the newest search's), the second always takes the latest store.
pub struct TranspositionTable {
    slots: Vec<Slot>,
    mask: usize,
    generation: AtomicU64,
}

const SLOT_BYTES: usize = 16;

impl TranspositionTable {
    /// A table using about `mb` megabytes (rounded down to a power of two slots, minimum 2^10).
    pub fn new(mb: usize) -> Self {
        let want = (mb.max(1) * 1024 * 1024 / SLOT_BYTES).max(1 << 10);
        let n = 1usize << (usize::BITS - 1 - want.leading_zeros());
        let slots = (0..n)
            .map(|_| Slot { check: AtomicU64::new(0), data: AtomicU64::new(0) })
            .collect();
        TranspositionTable { slots, mask: (n - 1) & !1, generation: AtomicU64::new(0) }
    }

    pub fn clear(&self) {
        for s in &self.slots {
            s.check.store(0, Ordering::Relaxed);
            s.data.store(0, Ordering::Relaxed);
        }
    }

    /// Start a new search: older entries become preferred for replacement.
    pub fn new_search(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn age(&self) -> u64 {
        self.generation.load(Ordering::Relaxed) & 0x3f
    }

    fn pack(e: &TtEntry, age: u64) -> u64 {
        (e.score as u32 as u64)
            | (u64::from(e.mv) << 32)
            | (u64::from(e.depth) << 48)
            | ((e.bound as u64) << 56)
            | (age << 58)
    }

    fn unpack(d: u64) -> Option<TtEntry> {
        let bound = match (d >> 56) & 3 {
            1 => Bound::Exact,
            2 => Bound::Lower,
            3 => Bound::Upper,
            _ => return None,
        };
        Some(TtEntry {
            score: d as u32 as i32,
            mv: (d >> 32) as u16,
            depth: (d >> 48) as u8,
            bound,
        })
    }

    pub fn probe(&self, hash: u64) -> Option<TtEntry> {
        let i = (hash as usize) & self.mask;
        for s in &self.slots[i..i + 2] {
            let data = s.data.load(Ordering::Relaxed);
            if s.check.load(Ordering::Relaxed) ^ data == hash {
                if let Some(e) = Self::unpack(data) {
                    return Some(e);
                }
            }
        }
        None
    }

    pub fn store(&self, hash: u64, entry: TtEntry) {
        let i = (hash as usize) & self.mask;
        let age = self.age();
        let data = Self::pack(&entry, age);
        let first = &self.slots[i];
        let second = &self.slots[i + 1];
        let old = first.data.load(Ordering::Relaxed);
        let old_hash = first.check.load(Ordering::Relaxed) ^ old;
        let old_depth = (old >> 48) as u8;
        let old_gen = old >> 58;
        let replace_first = old == 0
            || old_hash == hash
            || old_gen != age
            || entry.depth >= old_depth;
        let slot = if replace_first { first } else { second };
        let mut data = data;
        // Keep the old TT move if the new store has none for the same position.
        if entry.mv == 0 {
            let prev = slot.data.load(Ordering::Relaxed);
            if slot.check.load(Ordering::Relaxed) ^ prev == hash {
                data |= prev & (0xffff << 32);
            }
        }
        slot.check.store(hash ^ data, Ordering::Relaxed);
        slot.data.store(data, Ordering::Relaxed);
    }
}

/// 16-bit move code. Bits 0-5 to, 6-11 from, 12-14 kind (promotion role 2-5, 6 en passant,
/// 7 castle, 0 plain), bit 15 drop (then bits 12-14 hold the dropped role). Never 0 for a real move
/// (a plain move a1-a1 does not exist).
pub fn encode_move(m: &Move) -> u16 {
    match *m {
        Move::Normal { from, to, promotion, .. } => {
            let kind = promotion.map_or(0, |r| r as u16);
            (to as u16) | ((from as u16) << 6) | (kind << 12)
        }
        Move::EnPassant { from, to } => (to as u16) | ((from as u16) << 6) | (6 << 12),
        Move::Castle { king, rook } => (rook as u16) | ((king as u16) << 6) | (7 << 12),
        Move::Put { role, to } => (to as u16) | ((role as u16) << 12) | (1 << 15),
    }
}

/// `encode_move` for a swap (board A's move at a node where board B's seat is to move), so that it
/// cannot be confused with a move on B: the unused kind 1 marks a plain capture. Other swaps are
/// rare and get 0, which stands for no move.
fn encode_swap(m: &Move) -> u16 {
    match m {
        Move::Normal { capture: Some(_), promotion: None, .. } => encode_move(m) | (1 << 12),
        _ => 0,
    }
}

fn score_to_tt(score: i32, ply: i32) -> i32 {
    if score >= MATE - MAX_PLY {
        score + ply
    } else if score <= -(MATE - MAX_PLY) {
        score - ply
    } else {
        score
    }
}

fn score_from_tt(score: i32, ply: i32) -> i32 {
    if score >= MATE - MAX_PLY {
        score - ply
    } else if score <= -(MATE - MAX_PLY) {
        score + ply
    } else {
        score
    }
}

// ---------------------------------------------------------------------------------------------
// Per-thread heuristics

const HISTORY_MAX: i32 = 1 << 14;
const KILLER_PLIES: usize = MAX_PLY as usize + 8;

/// Killers and history for one thread. Kept across iterations of one search.
pub struct Heuristics {
    killers: Vec<[u16; 2]>,
    /// One capture killer per ply for quiescence.
    qkillers: Vec<u16>,
    /// Indexed by seat (`Game::seat_index`), piece kind (6 board roles then 6 drop roles) and target square.
    history: Vec<i32>,
    /// `check_ext`: plies of check extension used on the line to each ply. Written by the parent
    /// before each child, so it needs no undo (the root's children stay at 0).
    ext_line: Vec<u32>,
    /// `pair`: whether the move into each ply was quiet (no capture, promotion or check).
    /// Written by the parent before each child, like `ext_line`.
    quiet_line: Vec<bool>,
}

impl Heuristics {
    fn new() -> Self {
        Heuristics {
            killers: vec![[0; 2]; KILLER_PLIES],
            qkillers: vec![0; KILLER_PLIES],
            history: vec![0; 4 * 12 * 64],
            ext_line: vec![0; KILLER_PLIES + 1],
            quiet_line: vec![false; KILLER_PLIES + 1],
        }
    }

    fn history_index(seat: usize, m: &Move) -> usize {
        let kind = match m {
            Move::Put { role, .. } => 6 + *role as usize - 1,
            _ => m.role() as usize - 1,
        };
        (seat * 12 + kind) * 64 + m.to() as usize
    }

    fn reward(&mut self, seat: usize, m: &Move, depth: u32, ply: i32, opts: &Options) {
        if opts.killers {
            let code = encode_move(m);
            let k = &mut self.killers[ply as usize];
            if k[0] != code {
                k[1] = k[0];
                k[0] = code;
            }
        }
        if opts.history {
            let bonus = (depth * depth).min(400) as i32;
            self.update_history(seat, m, bonus);
        }
    }

    fn penalise(&mut self, seat: usize, m: &Move, depth: u32) {
        let bonus = (depth * depth).min(400) as i32;
        self.update_history(seat, m, -bonus);
    }

    fn update_history(&mut self, seat: usize, m: &Move, bonus: i32) {
        let h = &mut self.history[Self::history_index(seat, m)];
        *h += bonus - *h * bonus.abs() / HISTORY_MAX;
    }

    /// Between iterations: keep killers for the same plies, damp history.
    fn age(&mut self) {
        for h in &mut self.history {
            *h /= 2;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Search

struct Ctx<'a> {
    nodes: u64,
    qnodes: u64,
    seldepth: i32,
    control: &'a Control<'a>,
    tt: &'a TranspositionTable,
    opts: Options,
    heur: &'a mut Heuristics,
}

impl Ctx<'_> {
    #[inline]
    fn static_eval(&self, game: &Game) -> i32 {
        (self.control.eval)(game)
    }

    #[inline]
    fn tick(&mut self, ply: i32) -> Result<(), Stopped> {
        self.nodes += 1;
        if ply > self.seldepth {
            self.seldepth = ply;
        }
        if self.nodes & 1023 == 0 {
            if self.control.stop.load(Ordering::Relaxed) {
                return Err(Stopped);
            }
            if let Some(deadline) = self.control.deadline {
                if Instant::now() >= deadline {
                    return Err(Stopped);
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub best: Option<Move>,
    /// The board `best` is played on. Under Delay it can be board A although board B's seat is
    /// the one to move (a swap).
    pub best_board: usize,
    /// Team 1's point of view.
    pub score: i32,
    pub depth: u32,
    /// Deepest ply reached, quiescence included, in the last completed iteration.
    pub seldepth: u32,
    pub nodes: u64,
    /// Quiescence nodes, a subset of `nodes`.
    pub qnodes: u64,
}

fn terminal_score(result: i32, ply: i32) -> i32 {
    if result > 0 {
        result - ply
    } else if result < 0 {
        result + ply
    } else {
        0
    }
}

fn victim_value(role: Role) -> i32 {
    use shakmaty::Role::*;
    match role {
        Pawn => 100,
        Knight => 320,
        Bishop => 330,
        Rook => 500,
        Queen => 900,
        King => 0,
    }
}

/// The legal captures for the seat to move, in the order filtering `legal_moves()` gives them
/// (sorting is stable, so the order matters for identical results), without generating drops and
/// quiet moves.
fn capture_moves(game: &Game) -> MoveList {
    if game.result.is_some() {
        return MoveList::new();
    }
    let (idx, _) = game.seat_to_move();
    let captures = game.boards[idx].capture_moves();
    debug_assert_eq!(
        captures.as_slice(),
        game.legal_moves().into_iter().filter(is_capture).collect::<MoveList>().as_slice()
    );
    captures
}

fn is_capture(m: &Move) -> bool {
    matches!(m, Move::Normal { capture: Some(_), .. } | Move::EnPassant { .. })
}

fn is_quiet(m: &Move) -> bool {
    !is_capture(m) && m.promotion().is_none()
}

/// `sort_by_cached_key` (each key computed once, ties kept in order) without its heap allocation
/// for lists of up to 64 moves: (key, index) pairs are sorted in a stack array.
fn sort_moves_by_key(moves: &mut MoveList, mut key: impl FnMut(&Move) -> i32) {
    let n = moves.len();
    if n < 2 {
        return;
    }
    if n > 64 {
        moves.sort_by_cached_key(key);
        return;
    }
    let mut keyed = [0i64; 64];
    for (slot, (i, m)) in keyed.iter_mut().zip(moves.iter().enumerate()) {
        *slot = (i64::from(key(m)) << 8) | i as i64;
    }
    let keyed = &mut keyed[..n];
    keyed.sort_unstable();
    let old = moves.clone();
    for (slot, k) in moves.iter_mut().zip(keyed.iter()) {
        *slot = old[(k & 0xff) as usize];
    }
}

/// Captures first, ordered by victim value. Drops last. Used at the root and when no heuristics
/// apply.
fn plain_key(m: &Move) -> i32 {
    match m {
        Move::Normal { capture: Some(role), .. } => -victim_value(*role),
        Move::EnPassant { .. } => -1,
        Move::Put { .. } => 1,
        _ => 0,
    }
}

fn order(moves: &mut MoveList) {
    sort_moves_by_key(moves, plain_key);
}

/// Captures by victim value, then cheaper attacker first (MVV-LVA). Quiescence order.
fn order_captures(moves: &mut MoveList) {
    sort_moves_by_key(moves, |m| -capture_score(m));
}

fn capture_score(m: &Move) -> i32 {
    match m {
        Move::Normal { capture: Some(victim), role, promotion, .. } => {
            victim_value(*victim) * 16 - victim_value(*role) / 64 + promotion.map_or(0, victim_value)
        }
        Move::EnPassant { .. } => 100 * 16 - 100 / 64,
        _ => 0,
    }
}

const SCORE_TT: i32 = 1 << 30;
const SCORE_CAPTURE: i32 = 1 << 28;
const SCORE_KILLER: i32 = 1 << 26;
/// `check_order`: quiet checks sort below the killers and above other quiet moves.
const SCORE_CHECK: i32 = 1 << 24;

/// Whether `m` (legal for the side to move on `pos`) gives check. Cheap: direct attack from the
/// target square plus discovered attacks through the origin; castling and en passant are played.
fn gives_check(pos: &Crazyhouse, m: &Move) -> bool {
    use shakmaty::{attacks::attacks, Bitboard, Piece};
    let us = pos.turn();
    let board = pos.board();
    let Some(king) = board.king_of(!us) else { return false };
    match *m {
        Move::Put { role, to } => {
            let occ = board.occupied() | Bitboard::from(to);
            attacks(to, Piece { color: us, role }, occ).contains(king)
        }
        Move::Normal { role, from, to, promotion, .. } => {
            let occ = (board.occupied() ^ Bitboard::from(from)) | Bitboard::from(to);
            let role = promotion.unwrap_or(role);
            attacks(to, Piece { color: us, role }, occ).contains(king)
                || (board.attacks_to(king, us, occ) & !Bitboard::from(from)).any()
        }
        _ => {
            let mut copy = pos.clone();
            copy.play_unchecked(*m);
            copy.is_check()
        }
    }
}

/// `lmr_grade`: plies of reduction for a late quiet move (before killer/history adjustments).
fn graded_reduction(depth: u32, index: usize, div: f64) -> i32 {
    (LMR_BASE + (depth as f64).ln() * (index as f64).ln() / div) as i32
}

/// Higher sorts first: TT move, captures by victim (then cheaper attacker), queen promotions,
/// killers, then quiet moves and drops by history. Without history, quiet board moves come before
/// drops as in the plain order.
fn order_full(moves: &mut MoveList, tt_move: u16, seat: usize, ply: i32, pos: &Crazyhouse, ctx: &Ctx) {
    let killers = if ctx.opts.killers { ctx.heur.killers[ply as usize] } else { [0, 0] };
    let use_history = ctx.opts.history;
    let check_order = ctx.opts.check_order;
    sort_moves_by_key(moves, |m| {
        let code = encode_move(m);
        let score = if code == tt_move && tt_move != 0 {
            SCORE_TT
        } else {
            match m {
                Move::Normal { capture: Some(victim), role, promotion, .. } => {
                    SCORE_CAPTURE + victim_value(*victim) * 16 - victim_value(*role) / 64
                        + promotion.map_or(0, victim_value)
                }
                Move::EnPassant { .. } => SCORE_CAPTURE + 100 * 16,
                Move::Normal { promotion: Some(p), .. } => SCORE_CAPTURE + victim_value(*p),
                _ if code == killers[0] => SCORE_KILLER + 1,
                _ if code == killers[1] => SCORE_KILLER,
                _ => {
                    let h = if use_history {
                        ctx.heur.history[Heuristics::history_index(seat, m)]
                    } else {
                        0
                    };
                    // Tie-break: board moves before drops, as in the plain order.
                    let quiet = 2 * h + i32::from(!m.is_put());
                    if check_order && gives_check(pos, m) {
                        SCORE_CHECK + quiet
                    } else {
                        quiet
                    }
                }
            }
        };
        -score
    });
}

fn alphabeta(
    game: &Game,
    depth: u32,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    ctx.tick(ply)?;
    if let Some(result) = game.result {
        return Ok(terminal_score(result, ply));
    }
    if depth == 0 {
        // The restriction after a swap only avoids repeats in the main search.
        let mut unrestricted;
        let game = if game.fed.is_some() {
            unrestricted = game.clone();
            unrestricted.fed = None;
            &unrestricted
        } else {
            game
        };
        return if ctx.opts.qmode == QMode::Forced {
            quiescence(game, alpha, beta, ply, 0, ctx)
        } else {
            // Both boards' next seats still owe a reply to the main search's last moves.
            let pending = if ctx.opts.qreply { 0b11 } else { 0 };
            quiescence_sp(game, alpha, beta, ply, 0, pending, ctx)
        };
    }

    let hash = game.hash();
    let mut tt_move = 0u16;
    if ctx.opts.tt {
        if let Some(e) = ctx.tt.probe(hash) {
            tt_move = e.mv;
            if ctx.opts.tt_cutoffs && u32::from(e.depth) >= depth {
                let s = score_from_tt(e.score, ply);
                match e.bound {
                    Bound::Exact => return Ok(s),
                    Bound::Lower if s >= beta => return Ok(s),
                    Bound::Upper if s <= alpha => return Ok(s),
                    _ => {}
                }
            }
        }
    }

    let mut moves = game.legal_moves();
    let seat = game.seat_index();
    let (mover_board, _) = game.seat_to_move();
    let pos = &game.boards[mover_board];
    order_full(&mut moves, tt_move, seat, ply, pos, ctx);
    // Delay: swaps go after the captures, or first if the table move is one. At depth 1 the drop
    // they are for would not be searched, so they matter only if board B needs help.
    let mut swap_first = false;
    let mut swap_range = 0..0;
    if game.may_swap() && (depth > 1 || pos.is_check() || game.is_stuck(mover_board)) {
        let mut swaps = game.swap_moves();
        order_captures(&mut swaps);
        if tt_move != 0 {
            if let Some(at) = swaps.iter().position(|m| encode_swap(m) == tt_move) {
                moves.insert(0, swaps.remove(at));
                swap_first = true;
            }
        }
        let at = moves.iter().take_while(|m| !is_quiet(m) || encode_move(m) == tt_move).count();
        swap_range = at..at + swaps.len();
        for (k, m) in swaps.into_iter().enumerate() {
            moves.insert(at + k, m);
        }
    }
    if moves.is_empty() {
        return Ok(ctx.static_eval(game));
    }

    let (alpha0, beta0) = (alpha, beta);
    let maximise = game.team_to_move() == 1;
    let mut best = if maximise { -INF } else { INF };
    let mut best_move = 0u16;
    let killers = if ctx.opts.killers { ctx.heur.killers[ply as usize] } else { [0, 0] };
    let in_check = pos.is_check();
    let ext_so_far = ctx.heur.ext_line[ply as usize];
    // Second node of a same-team pair: the previous seat in the order is on this mover's team.
    let pair2 = ctx.opts.pair
        && ply > 0
        && !in_check
        && game.second_of_pair()
        && (!ctx.opts.pair_quiet || ctx.heur.quiet_line[ply as usize]);
    let lmp_limit = if (depth as usize) < 4 {
        let p = ctx.opts.pair_lmp[depth as usize];
        if pair2 && p != 0 { p } else { ctx.opts.lmp_count[depth as usize] }
    } else {
        0
    };
    // Static score for the low-depth pruning options (not in check, not at a PV node's root ply).
    let use_rfp = ctx.opts.rfp && depth <= ctx.opts.rfp_depth && !in_check && ply > 0;
    let use_fut = ctx.opts.futility && depth <= 2 && !in_check && ply > 0;
    let static_score = if use_rfp || use_fut { ctx.static_eval(game) } else { 0 };
    // Reverse futility (optional): the side to move's team is assumed to hold the static score,
    // so a score far beyond its bound cuts off without searching.
    if use_rfp && static_score.abs() < MATE / 2 {
        let margin = ctx.opts.rfp_margin * depth as i32;
        if maximise && static_score - margin >= beta {
            return Ok(static_score - margin);
        }
        if !maximise && static_score + margin <= alpha {
            return Ok(static_score + margin);
        }
    }
    // Futility (optional): quiet non-checking moves cannot bring the static score to the bound.
    let futile = use_fut && static_score.abs() < MATE / 2 && {
        let margin = ctx.opts.fut_margin[depth as usize];
        if maximise { static_score + margin <= alpha } else { static_score - margin >= beta }
    };
    let futile_score = if maximise { static_score + ctx.opts.fut_margin[depth.min(2) as usize] } else { static_score - ctx.opts.fut_margin[depth.min(2) as usize] };
    let mut swaps_seen = 0;
    for (i, m) in moves.iter().enumerate() {
        let swap = swap_first && i == 0 || swap_range.contains(&i);
        let (board, code) = if swap { (0, encode_swap(m)) } else { (mover_board, encode_move(m)) };
        // Swaps are never reduced or pruned, and do not count towards the limits for other moves.
        let index = i - swaps_seen;
        swaps_seen += usize::from(swap);
        let quiet = !swap && is_quiet(m) && code != tt_move;
        let checks = gives_check(&game.boards[board], m);
        let killer = code == killers[0] || code == killers[1];
        // Late-move pruning (optional): near the leaves, skip late quiet moves that do not give
        // check. Moves before the threshold have been searched, so `best` is already set.
        if ctx.opts.lmp
            && lmp_limit != 0
            && index >= lmp_limit as usize
            && quiet
            && !checks
            && !killer
            && !in_check
        {
            continue;
        }
        // Futility: fold the optimistic bound into `best` so a fail-low stays a valid bound.
        if futile && quiet && !checks && !killer && i > 0 {
            if if maximise { futile_score > best } else { futile_score < best } {
                best = futile_score;
            }
            continue;
        }
        let child = if swap { game.push_swap(*m) } else { game.push(*m) };
        debug_assert_eq!(checks, child.boards[board].is_check(), "gives_check {m:?}");
        // Check extension (optional): search the child deep enough that the checked seat's reply
        // is in the main search rather than at a stand-pat node, within a per-line budget.
        let mut ext = 0;
        if ctx.opts.check_ext && checks {
            let want = child.plies_until(board, child.boards[board].turn()) + 1;
            if want > depth - 1 {
                ext = (want - (depth - 1)).min(MAX_CHECK_EXT.saturating_sub(ext_so_far));
            }
        }
        if (ply as usize + 1) < ctx.heur.ext_line.len() {
            ctx.heur.ext_line[ply as usize + 1] = ext_so_far + ext;
            ctx.heur.quiet_line[ply as usize + 1] = is_quiet(m) && !checks;
        }
        let child_depth = depth - 1 + ext;
        // Late move reduction (optional): a late quiet move that does not give check is first
        // searched shallower with a null window, and searched in full only if it beats the
        // bound. Flat: one ply. Graded (`lmr_grade`): more for later moves at greater depth.
        let reduction = if ctx.opts.lmr && depth >= 3 && index >= LMR_MIN_INDEX && quiet && !checks {
            if ctx.opts.lmr_grade {
                let mut r = graded_reduction(depth, index, f64::from(ctx.opts.lmr_div) / 100.0);
                if killer {
                    r -= 1;
                }
                if ctx.opts.history && ctx.heur.history[Heuristics::history_index(seat, m)] > LMR_GOOD_HISTORY {
                    r -= 1;
                }
                if pair2 {
                    r += i32::from(ctx.opts.pair_lmr);
                }
                r.clamp(0, depth as i32 - 2) as u32
            } else {
                1
            }
        } else {
            0
        };
        if reduction > 0 {
            let d = child_depth - reduction;
            let s = if maximise {
                alphabeta(&child, d, alpha, alpha + 1, ply + 1, ctx)?
            } else {
                alphabeta(&child, d, beta - 1, beta, ply + 1, ctx)?
            };
            let beats = if maximise { s > alpha } else { s < beta };
            if !beats {
                // Fails to improve on the bound. Fold it into `best` so a fail-low bound stays
                // an upper bound on what was seen.
                if if maximise { s > best } else { s < best } {
                    best = s;
                    best_move = code;
                }
                continue;
            }
        }
        let score = if ctx.opts.pvs && i > 0 && beta - alpha > 1 {
            // Null window around the bound this side is trying to improve.
            if maximise {
                let s = alphabeta(&child, child_depth, alpha, alpha + 1, ply + 1, ctx)?;
                if s > alpha && s < beta {
                    alphabeta(&child, child_depth, alpha, beta, ply + 1, ctx)?
                } else {
                    s
                }
            } else {
                let s = alphabeta(&child, child_depth, beta - 1, beta, ply + 1, ctx)?;
                if s < beta && s > alpha {
                    alphabeta(&child, child_depth, alpha, beta, ply + 1, ctx)?
                } else {
                    s
                }
            }
        } else {
            alphabeta(&child, child_depth, alpha, beta, ply + 1, ctx)?
        };
        let improved = if maximise { score > best } else { score < best };
        if improved {
            best = score;
            best_move = code;
        }
        if maximise {
            alpha = alpha.max(best);
        } else {
            beta = beta.min(best);
        }
        if alpha >= beta {
            if is_quiet(m) && !swap && (ctx.opts.killers || ctx.opts.history) {
                ctx.heur.reward(seat, m, depth, ply, &ctx.opts);
                if ctx.opts.history {
                    for q in moves[..i].iter().filter(|q| is_quiet(q)) {
                        ctx.heur.penalise(seat, q, depth);
                    }
                }
            }
            break;
        }
    }

    if ctx.opts.tt {
        // Bounds are in team 1's terms at both node types: failing at or below the original alpha
        // means the true value is at most `best`; at or above beta, at least `best`.
        let bound = if best <= alpha0 {
            Bound::Upper
        } else if best >= beta0 {
            Bound::Lower
        } else {
            Bound::Exact
        };
        // A fail-low node has no trustworthy best move; keep any previous one.
        let mv = if bound == Bound::Upper && maximise || bound == Bound::Lower && !maximise {
            0
        } else {
            best_move
        };
        ctx.tt.store(
            hash,
            TtEntry { score: score_to_tt(best, ply), depth: depth.min(255) as u8, bound, mv },
        );
    }
    Ok(best)
}

fn quiescence(
    game: &Game,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    qply: u32,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    ctx.tick(ply)?;
    ctx.qnodes += 1;
    if let Some(result) = game.result {
        return Ok(terminal_score(result, ply));
    }
    // No pass in this model, so there is no stand-pat: search captures only, else evaluate.
    if qply >= QUIESCENCE_PLIES {
        return Ok(ctx.static_eval(game));
    }
    let mut captures = capture_moves(game);
    if captures.is_empty() {
        return Ok(ctx.static_eval(game));
    }
    order_captures(&mut captures);
    // The capture that last refuted a sibling at this ply goes first.
    let qkiller = if ctx.opts.killers { ctx.heur.qkillers[ply as usize] } else { 0 };
    if qkiller != 0 {
        if let Some(pos) = captures.iter().position(|m| encode_move(m) == qkiller) {
            captures[..=pos].rotate_right(1);
        }
    }

    let maximise = game.team_to_move() == 1;
    let mut best = if maximise { -INF } else { INF };
    for m in captures {
        let child = game.push(m);
        let score = quiescence(&child, alpha, beta, ply + 1, qply + 1, ctx)?;
        if maximise {
            best = best.max(score);
            alpha = alpha.max(best);
        } else {
            best = best.min(score);
            beta = beta.min(best);
        }
        if alpha >= beta {
            if ctx.opts.killers {
                ctx.heur.qkillers[ply as usize] = encode_move(&m);
            }
            break;
        }
    }
    Ok(best)
}

/// Quiescence with stand-pat (QMode::StandPat and QMode::Pass). Team minimax: at a team 1 node the
/// static score raises alpha, at a team 2 node it lowers beta.
fn quiescence_sp(
    game: &Game,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    qply: u32,
    pending: u8,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    ctx.tick(ply)?;
    ctx.qnodes += 1;
    if let Some(result) = game.result {
        return Ok(terminal_score(result, ply));
    }
    if qply >= QS_PLIES {
        return Ok(ctx.static_eval(game));
    }
    let mut pending = pending;
    if game.timing == Timing::Delay && (game.is_stuck(0) || game.is_stuck(1)) {
        if game.may_swap() {
            return quiescence_stuck(game, alpha, beta, ply, qply, pending, ctx);
        }
        // The opponent on the other board has no move and may be mated: like a board that owes a
        // reply, it must get its turn before anyone stands pat.
        pending |= 1 << (1 - game.seat_to_move().0);
    }
    // `qtt`: only where the node's value depends on the position alone (no pending replies, not
    // the first ply with its quiet checks, no pass mode).
    let use_tt = ctx.opts.qtt && qply > 0 && pending == 0 && ctx.opts.qmode != QMode::Pass;
    let hash = if use_tt { game.hash() } else { 0 };
    let mut tt_move = 0u16;
    if use_tt {
        if let Some(e) = ctx.tt.probe(hash) {
            tt_move = e.mv;
            let s = score_from_tt(e.score, ply);
            match e.bound {
                Bound::Exact => return Ok(s),
                Bound::Lower if s >= beta => return Ok(s),
                Bound::Upper if s <= alpha => return Ok(s),
                _ => {}
            }
        }
    }
    if use_tt {
        let (alpha0, beta0) = (alpha, beta);
        let mut best_move = 0u16;
        let best = quiescence_sp_body(game, alpha, beta, ply, qply, pending, tt_move, &mut best_move, ctx)?;
        let bound = if best <= alpha0 {
            Bound::Upper
        } else if best >= beta0 {
            Bound::Lower
        } else {
            Bound::Exact
        };
        ctx.tt.store(hash, TtEntry { score: score_to_tt(best, ply), depth: 0, bound, mv: best_move });
        return Ok(best);
    }
    let mut unused = 0u16;
    quiescence_sp_body(game, alpha, beta, ply, qply, pending, 0, &mut unused, ctx)
}

/// Delay, first half of a turn with a seat of this team unable to move: it is lost, or drawn if not
/// in check, unless its partner feeds it a piece or mates for good. So there is no stand-pat and
/// no pass, and every such move is searched.
fn quiescence_stuck(
    game: &Game,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    qply: u32,
    pending: u8,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    let maximise = game.team_to_move() == 1;
    // The stuck seat is on board B: board A's seat moves first. `swap_moves` has only the moves
    // that matter. Otherwise it is on board A, and B's seat moves first as usual; `push` ends the
    // game at once if a move does not help.
    let b_stuck = game.is_stuck(1);
    let (mover, mut moves) = if b_stuck { (0, game.swap_moves()) } else { (1, game.legal_moves()) };
    let mut best = if b_stuck {
        if maximise { -INF } else { INF }
    } else {
        moves.retain(|m| is_capture(m) || gives_check(&game.boards[1], m));
        terminal_score(game.stuck_score(0), ply + 1)
    };
    order(&mut moves);
    let child_pending = pending & !(1 << mover);
    for m in moves {
        let child = if b_stuck { game.push_swap(m) } else { game.push(m) };
        let score = quiescence_sp(&child, alpha, beta, ply + 1, qply + 1, child_pending, ctx)?;
        if maximise {
            best = best.max(score);
            alpha = alpha.max(best);
        } else {
            best = best.min(score);
            beta = beta.min(best);
        }
        if alpha >= beta {
            break;
        }
    }
    Ok(best)
}

/// `quiescence_sp` after the terminal and TT checks. `best_move` gets the capture that raised
/// the bound or cut off, if any (for `qtt`).
#[allow(clippy::too_many_arguments)]
fn quiescence_sp_body(
    game: &Game,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    qply: u32,
    pending: u8,
    tt_move: u16,
    best_move: &mut u16,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    let maximise = game.team_to_move() == 1;
    let (idx, _) = game.seat_to_move();
    // `qreply`: boards whose next seat has not moved yet in quiescence. This seat clears its own.
    let is_reply = pending & (1 << idx) != 0;
    let child_pending = pending & !(1 << idx);
    if ctx.opts.qevasion && game.boards[idx].is_check() {
        // In check: no stand-pat or pass; every evasion (drops included) is searched, so
        // quiescence sees mates.
        let mut moves = game.legal_moves();
        order(&mut moves);
        // `qchecks`: this seat answers a quiescence check given at qply 0 (it moves at qply 1, 2
        // or 3, depending on the seat order and passes). Mark the board again so the other board passes once more and the checker gets a follow-up
        // capture, e.g. the piece a forking drop attacks.
        let evasion_pending =
            if ctx.opts.qchecks && is_reply && qply <= 3 { child_pending | (1 << idx) } else { child_pending };
        let mut best = if maximise { -INF } else { INF };
        for m in moves {
            let child = game.push(m);
            let score = quiescence_sp(&child, alpha, beta, ply + 1, qply + 1, evasion_pending, ctx)?;
            if maximise {
                best = best.max(score);
                alpha = alpha.max(best);
            } else {
                best = best.min(score);
                beta = beta.min(best);
            }
            if alpha >= beta {
                break;
            }
        }
        return Ok(best);
    }
    // Standing pat here would drop the pending recapture on the other board: pass instead.
    let reply_owed = child_pending != 0;
    let must_pass = reply_owed || (ctx.opts.qmode == QMode::Pass && game.capture_pending[1 - idx]);
    let mut static_eval = None;
    if must_pass {
        // The pending recapture (or `qreply` reply) belongs to the side to move on the other
        // board. If that is this seat's partner, passing can only help this team, so the static
        // score is still a bound.
        let other = 1 - idx;
        let responder = crate::game::team_of(other, game.boards[other].turn());
        // Not if that seat is in check and `qevasion` makes it answer instead of standing pat.
        let forced = ctx.opts.qevasion && game.boards[other].is_check();
        if responder == game.team_to_move() && !forced {
            let s = ctx.static_eval(game);
            if (maximise && s >= beta) || (!maximise && s <= alpha) {
                return Ok(s);
            }
        }
    }
    let stand = if must_pass {
        match game.pass() {
            Some(child) => quiescence_sp(&child, alpha, beta, ply + 1, qply + 1, child_pending, ctx)?,
            None => ctx.static_eval(game),
        }
    } else {
        let s = ctx.static_eval(game);
        static_eval = Some(s);
        s
    };
    let mut best = stand;
    if maximise {
        if best >= beta {
            return Ok(best);
        }
        alpha = alpha.max(best);
    } else {
        if best <= alpha {
            return Ok(best);
        }
        beta = beta.min(best);
    }

    // Lite: while the other board waits for its recapture, only a recapture on this board is
    // searched here besides the pass.
    if must_pass && ctx.opts.qlite && !game.capture_pending[idx] {
        return Ok(best);
    }
    // `qreply`: a seat that only stands between the other board and its reply passes, unless it
    // has a recapture to make.
    if reply_owed && !is_reply && !game.capture_pending[idx] {
        return Ok(best);
    }
    let mut captures = capture_moves(game);
    order_captures(&mut captures);
    let qkiller = if ctx.opts.killers { ctx.heur.qkillers[ply as usize] } else { 0 };
    if qkiller != 0 {
        if let Some(pos) = captures.iter().position(|m| encode_move(m) == qkiller) {
            captures[..=pos].rotate_right(1);
        }
    }
    if tt_move != 0 {
        if let Some(pos) = captures.iter().position(|m| encode_move(m) == tt_move) {
            captures[..=pos].rotate_right(1);
        }
    }
    let in_check = game.boards[idx].is_check();
    let prune_losing = ctx.opts.qsee && !in_check;
    let prune_see = ctx.opts.see && !in_check;
    // Delta pruning bounds the gain by this one capture, which holds only if the opponent moves
    // next. If the partner moves next (SYM, MIX), it may add its own capture: no delta pruning.
    let static_eval = if game.next_team() == game.team_to_move() { None } else { static_eval };
    for m in captures {
        if prune_losing && obviously_losing(&game.boards[idx], &m) {
            continue;
        }
        if prune_see && see(&game.boards[idx], &m) < 0 {
            continue;
        }
        if let (true, Some(s)) = (ctx.opts.delta, static_eval) {
            // The capture removes the victim and hands it to the partner's pocket.
            let gain = 2 * capture_victim_value(&m) + m.promotion().map_or(0, victim_value) + DELTA_MARGIN;
            // Fail soft with the optimistic bound, so a fail-low result stays a valid bound.
            if maximise && s + gain <= alpha {
                best = best.max(s + gain);
                continue;
            }
            if !maximise && s - gain >= beta {
                best = best.min(s - gain);
                continue;
            }
        }
        let child = game.push(m);
        let score = quiescence_sp(&child, alpha, beta, ply + 1, qply + 1, child_pending, ctx)?;
        if (maximise && score > alpha) || (!maximise && score < beta) {
            *best_move = encode_move(&m);
        }
        if maximise {
            best = best.max(score);
            alpha = alpha.max(best);
        } else {
            best = best.min(score);
            beta = beta.min(best);
        }
        if alpha >= beta {
            if ctx.opts.killers {
                ctx.heur.qkillers[ply as usize] = encode_move(&m);
            }
            return Ok(best);
        }
    }
    if ctx.opts.qchecks && qply == 0 && !game.boards[idx].is_check() {
        best = quiet_checks(game, best, alpha, beta, ply, qply, child_pending, ctx)?;
    }
    Ok(best)
}

/// `qchecks`: the non-captures on the mover's board that give check, searched after the captures
/// at the first quiescence ply. A check onto a square the opponent attacks and the mover does not
/// defend is skipped unless it mates. The checked seat's board is marked pending, so the seats on
/// the other board pass until it has replied (with `qevasion`, by any evasion).
#[allow(clippy::too_many_arguments)]
fn quiet_checks(
    game: &Game,
    mut best: i32,
    mut alpha: i32,
    mut beta: i32,
    ply: i32,
    qply: u32,
    child_pending: u8,
    ctx: &mut Ctx,
) -> Result<i32, Stopped> {
    let maximise = game.team_to_move() == 1;
    let (idx, _) = game.seat_to_move();
    let mut checks: Vec<(Game, bool)> = Vec::new();
    let pos = &game.boards[idx];
    let us = pos.turn();
    let Some(king) = pos.board().king_of(!us) else { return Ok(best) };
    for m in checking_candidates(pos, king) {
        let child = game.push(m);
        // Under Delay a mate that a drop could block does not end the game, but is searched first
        // like one.
        let mates = child.result.is_some() || child.timing == Timing::Delay && child.is_stuck(idx);
        if !mates {
            let b = &child.boards[idx];
            if !b.is_check() {
                continue;
            }
            let to = m.to();
            let occ = b.board().occupied();
            let them = b.turn();
            if b.board().attacks_to(to, them, occ).any() && !b.board().attacks_to(to, !them, occ).any() {
                continue;
            }
        }
        checks.push((child, mates));
    }
    // Mates first.
    checks.sort_by_key(|(_, mates)| !*mates);
    for (child, _) in checks {
        let score = quiescence_sp(&child, alpha, beta, ply + 1, qply + 1, child_pending | (1 << idx), ctx)?;
        if maximise {
            best = best.max(score);
            alpha = alpha.max(best);
        } else {
            best = best.min(score);
            beta = beta.min(best);
        }
        if alpha >= beta {
            break;
        }
    }
    Ok(best)
}

/// The non-capturing moves of `pos` (side to move not in check) that give check: board moves
/// filtered by `gives_check`, then drops onto the squares from which the dropped piece attacks
/// `king`, in the order `legal_moves()` lists them.
fn checking_candidates(pos: &Crazyhouse, king: shakmaty::Square) -> MoveList {
    use shakmaty::{attacks::attacks, Bitboard, Piece};
    let us = pos.turn();
    let mut out = MoveList::new();
    for m in pos.board_moves() {
        if !is_capture(&m) && gives_check(pos, &m) {
            out.push(m);
        }
    }
    let occ = pos.board().occupied();
    let empty = !occ;
    let pocket = pos.pockets().expect("crazyhouse")[us];
    // A piece dropped on `to` attacks the king exactly when the same piece of the other colour on
    // the king's square attacks `to` (the drop square never blocks its own line).
    let roles = [Role::Knight, Role::Bishop, Role::Rook, Role::Queen];
    let squares = roles.map(|role| {
        if pocket[role] > 0 { attacks(king, Piece { color: us, role }, occ) & empty } else { Bitboard::EMPTY }
    });
    for to in squares.iter().fold(Bitboard::EMPTY, |a, b| a | *b) {
        for (role, sq) in roles.iter().zip(squares.iter()) {
            if sq.contains(to) {
                out.push(Move::Put { role: *role, to });
            }
        }
    }
    if pocket[Role::Pawn] > 0 {
        let sq = attacks(king, Piece { color: !us, role: Role::Pawn }, occ) & empty & !Bitboard::BACKRANKS;
        for to in sq {
            out.push(Move::Put { role: Role::Pawn, to });
        }
    }
    #[cfg(debug_assertions)]
    {
        let old: Vec<Move> = pos
            .legal_moves()
            .into_iter()
            .filter(|m| {
                !is_capture(m) && {
                    let mut copy = pos.clone();
                    copy.play_unchecked(*m);
                    copy.is_check()
                }
            })
            .collect();
        debug_assert_eq!(out.as_slice(), old.as_slice());
    }
    out
}

/// Static exchange evaluation of a capture on this board alone: the material balance (victim
/// values, pawn 100) of the best swap-off on the target square, each side free to stop. Captured
/// pieces really go to a partner's pocket; that doubles every term alike, so the sign is the same.
/// Pins are ignored. En passant and drops count as 0.
fn see(pos: &Crazyhouse, m: &Move) -> i32 {
    use shakmaty::Bitboard;
    let Move::Normal { role, from, to, capture, promotion } = *m else { return 0 };
    let b = pos.board();
    let value = |r: Role| if r == Role::King { 20_000 } else { victim_value(r) };
    let mut occ = b.occupied() ^ Bitboard::from(from);
    let mut gain = [0i32; 34];
    gain[0] = capture.map_or(0, victim_value) + promotion.map_or(0, |p| victim_value(p) - 100);
    let mut on_square = value(promotion.unwrap_or(role));
    let mut side = !pos.turn();
    let mut d = 0;
    loop {
        let attackers = b.attacks_to(to, side, occ) & occ;
        if attackers.is_empty() {
            break;
        }
        let Some((sq, r)) = [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen, Role::King]
            .into_iter()
            .find_map(|r| (attackers & b.by_role(r)).first().map(|sq| (sq, r)))
        else {
            break;
        };
        d += 1;
        gain[d] = on_square - gain[d - 1];
        if (-gain[d - 1]).max(gain[d]) < 0 || d == 32 {
            break;
        }
        on_square = value(r);
        occ ^= Bitboard::from(sq);
        side = !side;
    }
    while d > 0 {
        gain[d - 1] = -(-gain[d - 1]).max(gain[d]);
        d -= 1;
    }
    gain[0]
}

/// A capture by a piece worth more than its victim onto a square the opponent defends. The
/// defender's recapture alone loses material (and hands the bigger piece to the other team), so
/// quiescence skips it when the side to move may stand pat or pass instead.
fn obviously_losing(board: &shakmaty::variant::Crazyhouse, m: &Move) -> bool {
    let Move::Normal { role, from, to, capture: Some(victim), promotion: None } = *m else {
        return false;
    };
    if role == Role::King || victim_value(role) <= victim_value(victim) {
        return false;
    }
    let b = board.board();
    let occupied = b.occupied() ^ shakmaty::Bitboard::from(from);
    b.attacks_to(to, !board.turn(), occupied).any()
}

fn capture_victim_value(m: &Move) -> i32 {
    match m {
        Move::Normal { capture: Some(victim), .. } => victim_value(*victim),
        Move::EnPassant { .. } => 100,
        _ => 0,
    }
}

/// A root move and the board it is played on. Under Delay, a move on board A is a swap if board
/// B's seat is the one to move.
#[derive(Clone, Copy, PartialEq)]
struct RootMove {
    m: Move,
    board: usize,
}

impl RootMove {
    fn play(&self, game: &Game) -> Game {
        if self.board == game.seat_to_move().0 { game.push(self.m) } else { game.push_swap(self.m) }
    }
}

struct DepthResult {
    best: Option<RootMove>,
    score: i32,
    nodes: u64,
    qnodes: u64,
    seldepth: i32,
    /// Nodes spent under each root move, in `root_order` order.
    root_nodes: Vec<u64>,
}

/// Search the root to one fixed depth across `threads` workers. Returns Err if stopped part way,
/// in which case the caller keeps the previous depth's result.
fn search_depth(
    game: &Game,
    depth: u32,
    control: &Control,
    tt: &TranspositionTable,
    opts: Options,
    heuristics: &mut [Heuristics],
    root_order: &[RootMove],
) -> Result<DepthResult, Stopped> {
    let maximise = game.team_to_move() == 1;
    let alpha = AtomicI32::new(-INF); // team 1 bound, raised as results arrive
    let beta = AtomicI32::new(INF); // team 2 bound, lowered as results arrive
    let next = AtomicUsize::new(0);
    let best = Mutex::new((if maximise { -INF } else { INF }, None::<RootMove>));
    let total_nodes = AtomicUsize::new(0);
    let total_qnodes = AtomicUsize::new(0);
    let seldepth = AtomicI32::new(0);
    let stopped = AtomicBool::new(false);
    let root_nodes: Vec<AtomicU64> = root_order.iter().map(|_| AtomicU64::new(0)).collect();
    let first_done = AtomicBool::new(false);

    std::thread::scope(|scope| {
        for heur in heuristics.iter_mut() {
            let (alpha, beta, next, best, (total_nodes, total_qnodes), seldepth, stopped) =
                (&alpha, &beta, &next, &best, (&total_nodes, &total_qnodes), &seldepth, &stopped);
            let root_nodes = &root_nodes;
            let first_done = &first_done;
            scope.spawn(move || {
                let mut ctx = Ctx { nodes: 0, qnodes: 0, seldepth: 0, control, tt, opts, heur };
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= root_order.len() || stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    // Young brothers wait: the other root moves start once the first has set a
                    // bound, so they can use a null window instead of searching blind.
                    while i > 0 && !first_done.load(Ordering::Acquire) {
                        if stopped.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_micros(100));
                    }
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let m = root_order[i];
                    let child = m.play(game);
                    let (a, b) = (alpha.load(Ordering::Relaxed), beta.load(Ordering::Relaxed));
                    // After the first root move, try a null window first (PVS at the root).
                    let first = i == 0;
                    let nodes_before = ctx.nodes;
                    let bounded = if maximise { a > -INF } else { b < INF };
                    let result = if opts.pvs && !first && bounded {
                        let (na, nb) = if maximise { (a, a + 1) } else { (b - 1, b) };
                        match alphabeta(&child, depth - 1, na, nb, 1, &mut ctx) {
                            Ok(s) if (maximise && s > a) || (!maximise && s < b) => {
                                let (a, b) =
                                    (alpha.load(Ordering::Relaxed), beta.load(Ordering::Relaxed));
                                alphabeta(&child, depth - 1, a, b, 1, &mut ctx)
                            }
                            other => other,
                        }
                    } else {
                        alphabeta(&child, depth - 1, a, b, 1, &mut ctx)
                    };
                    let score = match result {
                        Ok(s) => s,
                        Err(Stopped) => {
                            stopped.store(true, Ordering::Relaxed);
                            break;
                        }
                    };
                    root_nodes[i].store(ctx.nodes - nodes_before, Ordering::Relaxed);
                    let mut guard = best.lock().unwrap();
                    if maximise {
                        if score > guard.0 {
                            *guard = (score, Some(m));
                        }
                        alpha.fetch_max(guard.0, Ordering::Relaxed);
                    } else {
                        if score < guard.0 {
                            *guard = (score, Some(m));
                        }
                        beta.fetch_min(guard.0, Ordering::Relaxed);
                    }
                    drop(guard);
                    if i == 0 {
                        first_done.store(true, Ordering::Release);
                    }
                }
                total_nodes.fetch_add(ctx.nodes as usize, Ordering::Relaxed);
                total_qnodes.fetch_add(ctx.qnodes as usize, Ordering::Relaxed);
                seldepth.fetch_max(ctx.seldepth, Ordering::Relaxed);
            });
        }
    });

    if stopped.load(Ordering::Relaxed) {
        return Err(Stopped);
    }
    let (score, best_move) = best.into_inner().unwrap();
    Ok(DepthResult {
        best: best_move,
        score,
        nodes: total_nodes.load(Ordering::Relaxed) as u64,
        qnodes: total_qnodes.load(Ordering::Relaxed) as u64,
        seldepth: seldepth.load(Ordering::Relaxed),
        root_nodes: root_nodes.iter().map(|n| n.load(Ordering::Relaxed)).collect(),
    })
}

/// Default table size for `search`, in megabytes.
pub const DEFAULT_HASH_MB: usize = 16;

/// Iterative deepening up to `max_depth` with default options and a fresh transposition table.
pub fn search(
    game: &Game,
    max_depth: u32,
    threads: usize,
    control: &Control,
    on_depth: impl FnMut(&SearchResult),
) -> SearchResult {
    let tt = TranspositionTable::new(DEFAULT_HASH_MB);
    search_with(game, max_depth, threads, control, Options::default(), &tt, on_depth)
}

/// Iterative deepening up to `max_depth`. Stops early on stop, deadline or a forced mate.
/// The table may be reused across searches (UCI keeps one per game).
pub fn search_with(
    game: &Game,
    max_depth: u32,
    threads: usize,
    control: &Control,
    opts: Options,
    tt: &TranspositionTable,
    mut on_depth: impl FnMut(&SearchResult),
) -> SearchResult {
    let seat_board = game.seat_to_move().0;
    let mut best =
        SearchResult { best: None, best_board: seat_board, score: 0, depth: 0, seldepth: 0, nodes: 0, qnodes: 0 };
    // Under Delay a position from real play can be lost in the model with no result set yet.
    if let Some(result) = game.model_result() {
        best.score = result;
        return best;
    }
    let on_board = |board: usize| move |m: Move| RootMove { m, board };
    let mut root_moves: Vec<RootMove> = game.legal_moves().into_iter().map(on_board(seat_board)).collect();
    // Delay: swaps join at depth 2, or at depth 1 if board B needs help, as in `alphabeta`.
    let mut swaps: Vec<RootMove> = game.swap_moves().into_iter().map(on_board(0)).collect();
    if game.boards[seat_board].is_check() || root_moves.is_empty() {
        root_moves.append(&mut swaps);
    }
    if root_moves.is_empty() {
        return best;
    }
    tt.new_search();
    let threads = threads.max(1);
    let mut heuristics: Vec<Heuristics> = (0..threads).map(|_| Heuristics::new()).collect();
    let mut total_nodes = 0u64;
    let mut total_qnodes = 0u64;

    root_moves.sort_by_key(|r| plain_key(&r.m));
    let mut root_nodes: Option<Vec<u64>> = None;
    let mut order_best: Option<RootMove> = None;
    for depth in 1..=max_depth {
        // Order root moves by the effort they took last iteration (a refuted move is usually
        // cheap), then put the previous best move first.
        if let (true, Some(counts)) = (opts.root_order, root_nodes.take()) {
            let mut pairs: Vec<(u64, RootMove)> = counts.into_iter().zip(root_moves.iter().copied()).collect();
            pairs.sort_by_key(|&(n, _)| std::cmp::Reverse(n));
            root_moves = pairs.into_iter().map(|(_, m)| m).collect();
        } else {
            root_moves.sort_by_key(|r| plain_key(&r.m));
        }
        if depth > 1 {
            root_moves.append(&mut swaps);
        }
        if let Some(prev) = &order_best {
            if let Some(pos) = root_moves.iter().position(|m| m == prev) {
                root_moves[..=pos].rotate_right(1);
            }
        }
        match search_depth(game, depth, control, tt, opts, &mut heuristics, &root_moves) {
            Ok(r) => {
                total_nodes += r.nodes;
                total_qnodes += r.qnodes;
                root_nodes = Some(r.root_nodes);
                order_best = r.best;
                let mate = r.score.abs() >= MATE - MAX_PLY;
                // With `parity`, an iteration whose last ply leaves the reply on the same board
                // outside quiescence only orders moves for the next one.
                // The last main-search move is at phase + depth - 1; its board's reply is next if
                // the following seat is on the same board. Orders with no such pair (SYM) accept
                // every depth.
                let seats = game.order.seats();
                let same_board = |p: u32| seats[(p % 4) as usize].0 == seats[((p + 3) % 4) as usize].0;
                let any_same = (0..4).any(same_board);
                let leaf_ok = !opts.parity || !any_same || same_board(u32::from(game.phase) + depth);
                if leaf_ok || mate || best.best.is_none() {
                    best = SearchResult {
                        best: r.best.map(|b| b.m),
                        best_board: r.best.map_or(seat_board, |b| b.board),
                        score: r.score,
                        depth,
                        seldepth: r.seldepth.max(0) as u32,
                        nodes: total_nodes,
                        qnodes: total_qnodes,
                    };
                    on_depth(&best);
                } else {
                    best.nodes = total_nodes;
                    best.qnodes = total_qnodes;
                }
                if mate && swaps.is_empty() {
                    break;
                }
            }
            Err(Stopped) => break,
        }
        for h in &mut heuristics {
            h.age();
        }
    }
    best
}
