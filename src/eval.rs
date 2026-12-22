//! Hand-written evaluation, positive when team 1 is ahead (centipawns).
//!
//! Every positional term has a weight in percent (100 = as designed, 0 = off), so variants can be
//! tested by ablation. Terms: tapered middlegame/endgame scores, pawn structure, bishop pair, rook
//! files, mobility, centralisation, king shelter, king danger (vulnerable squares), and pocket
//! pieces discounted by how many plies until their holder can drop them.

use shakmaty::{attacks, variant::Crazyhouse, Bitboard, Color, Piece, Position, Role, Square};

use crate::game::Game;

type Score = (i32, i32); // (middlegame, endgame)

const MAX_PHASE: i32 = 24;

/// Percent weights for each term. `DEFAULT` is the design; ablations change single fields.
#[derive(Clone, Copy, Debug)]
pub struct Weights {
    pub pocket_wait: i32,   // waiting-time discount on pocket pieces
    pub pocket_pawn: i32,   // extra discount for pawns in a pocket (no drops on back ranks)
    pub centre: i32,        // knight and bishop centralisation
    pub mobility: i32,      // mobility of knights, bishops, rooks, queens
    pub bishop_pair: i32,
    pub rook_files: i32,    // rook on open or semi-open file
    pub passed: i32,        // passed pawns
    pub structure: i32,     // doubled and isolated pawns
    pub shelter: i32,       // own pawns in front of the king
    pub king_danger: i32,   // vulnerable squares around the king (attacked and undefended)
    pub drop_threat: i32,   // undefended empty king-zone squares when the enemy holds drops
    /// Enemy pocket pieces by type added to the king-danger attack units, when the king zone has
    /// an undefended square they can be dropped on.
    pub drop_danger: i32,
    /// Taper each board by its own phase (pieces on that board plus both pockets on it) instead
    /// of one phase summed over both boards. A flag: 0 = summed (old), anything else = per board.
    pub phase_board: i32,
    /// Percent of its value a pocket piece counts, on top of the pawn and waiting discounts
    /// (100 = same as on the board; 110-115 = the drop-game premium for pieces in hand).
    pub pocket_bonus: i32,
    /// Safe drop checks in king danger: for each piece type the enemy holds on this board, empty
    /// squares we do not defend from which a dropped piece of that type would give check.
    pub safe_checks: i32,
    /// Boxed king: no flight square and the enemy has a safe drop check (needs nothing else on).
    pub boxed_king: i32,
    /// Piece values in centipawns: pawn, knight, bishop, rook, queen. Not a percent.
    pub values: [i32; 5],
}

impl Weights {
    pub const DEFAULT: Weights = Weights {
        // Off: at depth 3 (reference search with stand-pat) switching the waiting discount off
        // gained +44 +/- 36 Elo on 100 opening pairs and +35 +/- 33 on 100 fresh pairs; at depth 2
        // with the engine search it was neutral (+8 +/- 20). See results/ablation-*.txt.
        pocket_wait: 0,
        pocket_pawn: 100,
        centre: 100,
        mobility: 100,
        bishop_pair: 100,
        rook_files: 100,
        passed: 100,
        structure: 100,
        shelter: 100,
        king_danger: 100,
        drop_threat: 100,
        drop_danger: 0,
        phase_board: 0,
        // Off: 112% pocket premium with pocket pawns at 100% scored -23 +/- 42 (60 pairs, depth 3).
        pocket_bonus: 100,
        // Off: +53 +/- 46 on openings 1-60 but -29 +/- 55 on fresh openings 501-560 (pooled about
        // +12) at depth 3 with stand-pat. See results/eval-quickwins.txt.
        safe_checks: 0,
        // Off: with safe_checks it scored +41 +/- 40, no better than safe_checks alone.
        boxed_king: 0,
        values: VALUES,
    };

    /// Every positional term off, pocket discounts off: material with pocket pieces counted in full.
    pub const OFF: Weights = Weights {
        pocket_wait: 0,
        pocket_pawn: 0,
        centre: 0,
        mobility: 0,
        bishop_pair: 0,
        rook_files: 0,
        passed: 0,
        structure: 0,
        shelter: 0,
        king_danger: 0,
        drop_threat: 0,
        drop_danger: 0,
        phase_board: 0,
        pocket_bonus: 100,
        safe_checks: 0,
        boxed_king: 0,
        values: VALUES,
    };
}

fn scale(value: i32, percent: i32) -> i32 {
    value * percent / 100
}

/// Standard piece values: pawn, knight, bishop, rook, queen.
pub const VALUES: [i32; 5] = [100, 320, 330, 500, 900];

fn value_in(values: &[i32; 5], role: Role) -> i32 {
    match role {
        Role::King => 0,
        r => values[r as usize - 1],
    }
}

fn value(role: Role) -> i32 {
    value_in(&VALUES, role)
}

/// Weight of a role in the game phase: 0 for pawns and kings.
fn phase_weight(role: Role) -> i32 {
    match role {
        Role::Knight | Role::Bishop => 1,
        Role::Rook => 2,
        Role::Queen => 4,
        _ => 0,
    }
}

fn file_of(sq: Square) -> i32 {
    u32::from(sq) as i32 % 8
}

/// Rank of square index `sq` from `color`'s side (0 = own back rank).
const fn rel_rank(sq: usize, color: usize) -> i32 {
    let r = (sq / 8) as i32;
    if color == 0 { r } else { 7 - r }
}

// Precomputed masks, indexed by [colour (0 = white)][square] where they depend on colour.

const FILE_A: u64 = 0x0101_0101_0101_0101;
const FILE_H: u64 = FILE_A << 7;

const fn file_mask(f: i32) -> u64 {
    if f < 0 || f > 7 { 0 } else { FILE_A << f }
}

/// Distance from the centre: 0 on the four central squares, 3 in a corner.
const CENTRE_DISTANCE: [i32; 64] = {
    let mut t = [0; 64];
    let mut sq = 0;
    while sq < 64 {
        let f = (sq % 8) as i32;
        let r = (sq / 8) as i32;
        let df = (2 * f - 7).abs();
        let dr = (2 * r - 7).abs();
        t[sq] = (if df > dr { df } else { dr }) / 2;
        sq += 1;
    }
    t
};

/// Squares on the same or adjacent files strictly ahead of a pawn, from its colour's side:
/// a pawn is passed when no enemy pawn stands there.
const PASSED_SPAN: [[u64; 64]; 2] = {
    let mut t = [[0u64; 64]; 2];
    let mut c = 0;
    while c < 2 {
        let mut sq = 0;
        while sq < 64 {
            let f = (sq % 8) as i32;
            let files = file_mask(f - 1) | file_mask(f) | file_mask(f + 1);
            let mut ahead = 0u64;
            let mut s = 0;
            while s < 64 {
                if rel_rank(s, c) > rel_rank(sq, c) {
                    ahead |= 1u64 << s;
                }
                s += 1;
            }
            t[c][sq] = files & ahead;
            sq += 1;
        }
        c += 1;
    }
    t
};

/// Files next to file f.
const ADJACENT_FILES: [u64; 8] = {
    let mut t = [0u64; 8];
    let mut f = 0;
    while f < 8 {
        t[f as usize] = file_mask(f - 1) | file_mask(f + 1);
        f += 1;
    }
    t
};

/// Shelter squares for a king: the king's file and its neighbours, one or two ranks ahead.
const SHELTER: [[u64; 64]; 2] = {
    let mut t = [[0u64; 64]; 2];
    let mut c = 0;
    while c < 2 {
        let mut k = 0;
        while k < 64 {
            let f = (k % 8) as i32;
            let files = file_mask(f - 1) | file_mask(f) | file_mask(f + 1);
            let mut m = 0u64;
            let mut s = 0;
            while s < 64 {
                let d = rel_rank(s, c) - rel_rank(k, c);
                if d >= 1 && d <= 2 {
                    m |= 1u64 << s;
                }
                s += 1;
            }
            t[c][k] = files & m;
            k += 1;
        }
        c += 1;
    }
    t
};

/// Squares attacked by `color`'s pawns, as two sets (towards the a-file and towards the h-file),
/// so a square attacked by two pawns is counted twice when both are counted.
#[inline(always)]
fn pawn_attack_sets(pawns: u64, color: Color) -> (u64, u64) {
    match color {
        Color::White => ((pawns & !FILE_A) << 7, (pawns & !FILE_H) << 9),
        Color::Black => ((pawns & !FILE_A) >> 9, (pawns & !FILE_H) >> 7),
    }
}

#[inline(always)]
fn count(bb: u64) -> i32 {
    bb.count_ones() as i32
}

/// Percent of a pocket piece's value counted, by plies until the holder's next turn (0..=3).
const WAIT_PERCENT: [i32; 4] = [100, 100, 90, 80];

/// Attack information for one colour on one board, shared between mobility and king danger.
#[derive(Clone, Copy, Default)]
struct Attacks {
    /// Squares attacked by any piece except the king (the king does not defend its own zone).
    defends: u64,
    /// Squares attacked by any piece including the king.
    attacks: u64,
    /// Sum over the enemy king's zone squares of the number of our pieces attacking each.
    zone_units: i32,
}

/// Every term except king danger for one colour on one board, plus its attack information.
/// `enemy_zone` is the enemy king's zone (empty without a king). Returns (mg, eg), the phase
/// contribution, and the attacks.
#[inline(always)]
fn side_terms(board: &Crazyhouse, color: Color, wait_pct: i32, enemy_zone: u64, w: &Weights) -> (Score, i32, Attacks) {
    let mut mg = 0;
    let mut eg = 0;
    let mut phase = 0;
    let bd = board.board();
    let ci = color as usize ^ 1; // shakmaty: Black = 0, White = 1; tables use White = 0.
    let occ = bd.occupied();
    let own = bd.by_color(color);
    let not_own = !own;
    let own_pawns = bd.by_piece(Piece { color, role: Role::Pawn }).0;
    let enemy_pawns = bd.by_piece(Piece { color: !color, role: Role::Pawn }).0;

    // Material: board pieces at full value, pocket pieces discounted by waiting time.
    let pocket = board.pockets().map(|p| p[color]);
    let pawn_pct = scale(90, w.pocket_pawn) + (100 - w.pocket_pawn);
    let wait = scale(wait_pct, 100);
    for role in [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen] {
        let on_board = (bd.by_role(role) & own).count() as i32;
        let in_pocket = pocket.map_or(0, |p| p[role] as i32);
        let pct = if role == Role::Pawn { pawn_pct } else { 100 };
        let pct = scale(pct, 100) * wait / 100 * w.pocket_bonus / 100;
        let v = w.values[role as usize - 1];
        let total = on_board * v + in_pocket * v * pct / 100;
        mg += total;
        eg += total;
        phase += on_board * phase_weight(role);
    }

    let mut att = Attacks::default();

    // Pawn attacks feed king danger only.
    let (pw, pe) = pawn_attack_sets(own_pawns, color);
    att.defends = pw | pe;
    att.zone_units = count(pw & enemy_zone) + count(pe & enemy_zone);

    // Centralisation and mobility.
    for sq in bd.by_piece(Piece { color, role: Role::Knight }) {
        let a = attacks::knight_attacks(sq);
        let mob = (a & not_own).count() as i32;
        let cd = CENTRE_DISTANCE[sq as usize];
        mg += scale(4 * mob, w.mobility) - scale(4 * cd, w.centre);
        eg += scale(4 * mob, w.mobility) - scale(2 * cd, w.centre);
        att.defends |= a.0;
        att.zone_units += count(a.0 & enemy_zone);
    }
    let bishops = bd.by_piece(Piece { color, role: Role::Bishop });
    for sq in bishops {
        let a = attacks::bishop_attacks(sq, occ);
        let mob = (a & not_own).count() as i32;
        let cd = CENTRE_DISTANCE[sq as usize];
        mg += scale(5 * mob, w.mobility) - scale(2 * cd, w.centre);
        eg += scale(4 * mob, w.mobility) - scale(cd, w.centre);
        att.defends |= a.0;
        att.zone_units += count(a.0 & enemy_zone);
    }
    if bishops.more_than_one() {
        mg += scale(30, w.bishop_pair);
        eg += scale(50, w.bishop_pair);
    }
    for sq in bd.by_piece(Piece { color, role: Role::Rook }) {
        let a = attacks::rook_attacks(sq, occ);
        let mob = (a & not_own).count() as i32;
        mg += scale(2 * mob, w.mobility);
        eg += scale(3 * mob, w.mobility);
        let file = file_mask(file_of(sq));
        if own_pawns & file == 0 {
            let bonus = if enemy_pawns & file == 0 { 20 } else { 10 };
            mg += scale(bonus, w.rook_files);
        }
        att.defends |= a.0;
        att.zone_units += count(a.0 & enemy_zone);
    }
    for sq in bd.by_piece(Piece { color, role: Role::Queen }) {
        let a = attacks::queen_attacks(sq, occ);
        let mob = (a & not_own).count() as i32;
        mg += scale(mob, w.mobility);
        eg += scale(2 * mob, w.mobility);
        att.defends |= a.0;
        att.zone_units += count(a.0 & enemy_zone);
    }
    att.attacks = att.defends;
    let king = bd.king_of(color);
    if let Some(k) = king {
        let a = attacks::king_attacks(k).0;
        att.attacks |= a;
        att.zone_units += count(a & enemy_zone);
    }

    // Pawn structure: passed, isolated, doubled.
    let mut pawns = own_pawns;
    while pawns != 0 {
        let sq = pawns.trailing_zeros() as usize;
        pawns &= pawns - 1;
        if enemy_pawns & PASSED_SPAN[ci][sq] == 0 {
            let r = rel_rank(sq, ci);
            mg += scale(10 + 5 * r, w.passed);
            eg += scale(20 + 15 * r, w.passed);
        }
        if own_pawns & ADJACENT_FILES[sq % 8] == 0 {
            mg -= scale(10, w.structure);
            eg -= scale(15, w.structure);
        }
    }
    // Doubled: only when there are more pawns than files holding them.
    let mut files = own_pawns | (own_pawns >> 32);
    files |= files >> 16;
    files |= files >> 8;
    files &= 0xff;
    if count(own_pawns) > count(files) {
        while files != 0 {
            let f = files.trailing_zeros();
            files &= files - 1;
            let on_file = count(own_pawns & (FILE_A << f));
            if on_file > 1 {
                mg -= scale(10 * (on_file - 1), w.structure);
                eg -= scale(20 * (on_file - 1), w.structure);
            }
        }
    }

    // King shelter in the middlegame.
    if let Some(k) = king {
        let shelter = count(own_pawns & SHELTER[ci][k as usize]);
        mg += scale(10 * shelter, w.shelter);
    }

    ((mg, eg), phase.min(MAX_PHASE), att)
}

/// Vulnerable squares around `color`'s king, as a penalty in centipawns.
///
/// A king-zone square is vulnerable when the enemy attacks it and none of our pieces defend it.
/// The king does not defend itself. When the enemy holds pieces in its pocket on this board, an
/// undefended empty zone square is a drop target even if nothing attacks it yet. Attack units are
/// the number of (enemy piece, zone square) attack pairs.
#[inline(always)]
fn king_danger(board: &Crazyhouse, color: Color, zone: u64, own: &Attacks, enemy: &Attacks, w: &Weights) -> i32 {
    if zone == 0 {
        return 0;
    }
    let occ = board.board().occupied().0;
    let (enemy_pawn_drops, enemy_piece_drops) = board.pockets().map_or((0, 0), |p| {
        let p = &p[!color];
        (p.pawn, p.knight as u32 + p.bishop as u32 + p.rook as u32 + p.queen as u32)
    });
    // Squares the enemy can drop on: pawns cannot be dropped on the first or last rank.
    let droppable = if enemy_piece_drops > 0 {
        !occ
    } else if enemy_pawn_drops > 0 {
        !occ & !Bitboard::BACKRANKS.0
    } else {
        0
    };
    let undefended = zone & !own.defends;
    let mut attack_units = enemy.zone_units;
    let vulnerable = count(undefended & enemy.attacks);
    let drop_targets = count(undefended & droppable);
    if w.drop_danger != 0 && drop_targets > 0 {
        attack_units += drop_units(board, !color, undefended & !occ, w.drop_danger);
    }
    // Attack units in tenths, so the drop-check terms can add fractions of a unit.
    let mut tenths = 10 * attack_units;
    if (w.safe_checks != 0 || w.boxed_king != 0) && (enemy_piece_drops > 0 || enemy_pawn_drops > 0) {
        tenths += drop_check_tenths(board, color, own, enemy, w);
    }
    let attack = scale(2 * tenths * tenths / 100 + 12 * vulnerable, w.king_danger);
    let drops = scale(20 * drop_targets, w.drop_threat);
    (attack + drops).min(800)
}

/// Safe drop checks against `color`'s king, in tenths of an attack unit: for each piece type the
/// enemy holds, whether an empty square we do not defend lets a drop of it give check (knight 3
/// units, +1 for two or more squares; rook lines 3/+1; diagonals 2/+1; pawn 1, not on the back
/// ranks; a queen counts for both line types), at most 8 units, scaled by `safe_checks`. Plus 4
/// units scaled by `boxed_king` when the king also has no flight square.
#[inline(always)]
fn drop_check_tenths(board: &Crazyhouse, color: Color, own: &Attacks, enemy: &Attacks, w: &Weights) -> i32 {
    let (Some(k), Some(p)) = (board.board().king_of(color), board.pockets()) else {
        return 0;
    };
    let p = &p[!color];
    let bd = board.board();
    let occ = bd.occupied();
    let safe = !occ.0 & !own.defends;
    let kind = |held: bool, squares: u64, single: i32| -> i32 {
        if !held || squares == 0 {
            0
        } else if squares & (squares - 1) == 0 {
            single
        } else {
            single + 10
        }
    };
    let mut t = kind(p.knight > 0, attacks::knight_attacks(k).0 & safe, 30)
        + kind(p.rook > 0 || p.queen > 0, attacks::rook_attacks(k, occ).0 & safe, 30)
        + kind(p.bishop > 0 || p.queen > 0, attacks::bishop_attacks(k, occ).0 & safe, 20)
        + kind(p.pawn > 0, attacks::pawn_attacks(color, k).0 & safe & !Bitboard::BACKRANKS.0, 10);
    if t == 0 {
        return 0;
    }
    t = scale(t.min(80), w.safe_checks);
    if w.boxed_king != 0 {
        let flights = attacks::king_attacks(k).0 & !bd.by_color(color).0 & !enemy.attacks;
        if flights == 0 {
            t += scale(40, w.boxed_king);
        }
    }
    t
}

/// Attack units for the pieces `dropper` holds on this board, which could be dropped on the
/// undefended empty zone squares `targets`: pawn 1 (not on the back ranks), knight 2, bishop 1,
/// rook 2, queen 4, at most 8 in all, scaled by `percent`.
#[inline(always)]
fn drop_units(board: &Crazyhouse, dropper: Color, targets: u64, percent: i32) -> i32 {
    let Some(p) = board.pockets() else {
        return 0;
    };
    let p = &p[dropper];
    let pawn_ok = targets & !Bitboard::BACKRANKS.0 != 0;
    let units = if pawn_ok { p.pawn as i32 } else { 0 }
        + 2 * p.knight as i32
        + p.bishop as i32
        + 2 * p.rook as i32
        + 4 * p.queen as i32;
    scale(units.min(8), percent)
}

/// Both colours on one board: [white, black] scores and phase contributions.
#[inline(always)]
fn board_terms(board: &Crazyhouse, wait_white: i32, wait_black: i32, w: &Weights) -> [(Score, i32); 2] {
    let bd = board.board();
    let zone = |c: Color| bd.king_of(c).map_or(0, |k| attacks::king_attacks(k).0);
    let (zw, zb) = (zone(Color::White), zone(Color::Black));
    let ((mut sw, pw), aw) = {
        let (s, p, a) = side_terms(board, Color::White, wait_white, zb, w);
        ((s, p), a)
    };
    let ((mut sb, pb), ab) = {
        let (s, p, a) = side_terms(board, Color::Black, wait_black, zw, w);
        ((s, p), a)
    };
    sw.0 -= king_danger(board, Color::White, zw, &aw, &ab, w);
    sb.0 -= king_danger(board, Color::Black, zb, &ab, &aw, w);
    [(sw, pw), (sb, pb)]
}

/// Team 1 (A-White + B-Black) minus team 2 (A-Black + B-White), in centipawns, with weights.
pub fn evaluate_with(game: &Game, w: &Weights) -> i32 {
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("popcnt") {
            // SAFETY: the CPU supports POPCNT, checked just above.
            return unsafe { evaluate_popcnt(game, w) };
        }
    }
    evaluate_impl(game, w)
}

/// The same code compiled with the POPCNT instruction: the default x86-64 target lacks it, and
/// the evaluation counts many bitboards.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "popcnt")]
unsafe fn evaluate_popcnt(game: &Game, w: &Weights) -> i32 {
    evaluate_impl(game, w)
}

#[inline(always)]
fn evaluate_impl(game: &Game, w: &Weights) -> i32 {
    evaluate_from(game, w, |idx, wait_white, wait_black| board_terms(&game.boards[idx], wait_white, wait_black, w))
}

/// The evaluation, with the per-board terms supplied by `terms(board index, white wait, black
/// wait)`, which must return exactly `board_terms` for that board.
#[inline(always)]
fn evaluate_from(game: &Game, w: &Weights, mut terms: impl FnMut(usize, i32, i32) -> [(Score, i32); 2]) -> i32 {
    let [a, b] = &game.boards;
    let phase_now = game.phase as i32;
    // Plies until a seat moves next, from its index in the game's order.
    let order = game.order;
    let wait = |board: usize, color: Color| {
        let idx = order.index_of(board, color) as i32;
        let pct = WAIT_PERCENT[((idx - phase_now).rem_euclid(4)) as usize];
        // Scale the discount, not the percent: weight 0 means no discount.
        100 - scale(100 - pct, w.pocket_wait)
    };

    let [(aw, paw), (ab, pab)] = terms(0, wait(0, Color::White), wait(0, Color::Black));
    let [(bw, pbw), (bb, pbb)] = terms(1, wait(1, Color::White), wait(1, Color::Black));

    if w.phase_board == 0 {
        let mg = aw.0 + bb.0 - ab.0 - bw.0;
        let eg = aw.1 + bb.1 - ab.1 - bw.1;
        let phase = (paw + pab + pbw + pbb).min(MAX_PHASE);
        return (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE;
    }
    // Per board: pieces on the board plus pieces in either pocket on it, capped at one full set.
    let taper = |board: &Crazyhouse, on_board: i32, mg: i32, eg: i32| {
        let phase = (on_board + pocket_phase(board)).min(MAX_PHASE);
        (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE
    };
    // The side phases are each capped at MAX_PHASE, and so is the sum, so this equals the
    // uncapped total.
    taper(a, paw + pab, aw.0 - ab.0, aw.1 - ab.1) + taper(b, pbw + pbb, bb.0 - bw.0, bb.1 - bw.1)
}

/// Phase weight of the pieces in both pockets of a board.
fn pocket_phase(board: &Crazyhouse) -> i32 {
    board.pockets().map_or(0, |p| {
        p.black.knight as i32 + p.black.bishop as i32 + 2 * p.black.rook as i32 + 4 * p.black.queen as i32
            + p.white.knight as i32 + p.white.bishop as i32 + 2 * p.white.rook as i32 + 4 * p.white.queen as i32
    })
}

/// One slot of the per-board cache: the board's Zobrist hash and its `board_terms`.
#[derive(Clone, Copy, Default)]
struct BoardEntry {
    key: u64,
    terms: [(Score, i32); 2],
}

/// Entries in each thread's per-board cache (a power of two).
const BOARD_CACHE_SIZE: usize = 1 << 13;

thread_local! {
    /// Per-thread cache of `board_terms` under `Weights::DEFAULT`, keyed by the board's Zobrist
    /// hash. A move on one board leaves the other board (pieces and pockets) unchanged unless it
    /// captures, so about half of the board evaluations in a search repeat the parent's.
    static BOARD_CACHE: std::cell::RefCell<Vec<BoardEntry>> =
        std::cell::RefCell::new(vec![BoardEntry::default(); BOARD_CACHE_SIZE]);
}

/// `board_terms` under the default weights for board `idx` of `game`, through the cache.
/// Board terms depend only on that board (pieces and its pockets) and the waiting percentages,
/// which are always 100 when `pocket_wait` is 0; the hash covers pieces and pockets.
#[inline(always)]
fn cached_board_terms(cache: &mut [BoardEntry], game: &Game, idx: usize, wait_white: i32, wait_black: i32) -> [(Score, i32); 2] {
    let key = game.board_hash(idx);
    let slot = &mut cache[(key as usize) & (BOARD_CACHE_SIZE - 1)];
    if slot.key == key {
        return slot.terms;
    }
    let terms = board_terms(&game.boards[idx], wait_white, wait_black, &Weights::DEFAULT);
    *slot = BoardEntry { key, terms };
    terms
}

#[inline(always)]
fn evaluate_default_cached(game: &Game) -> i32 {
    BOARD_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        evaluate_from(game, &Weights::DEFAULT, |idx, ww, wb| cached_board_terms(&mut cache, game, idx, ww, wb))
    })
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "popcnt")]
unsafe fn evaluate_default_cached_popcnt(game: &Game) -> i32 {
    evaluate_default_cached(game)
}

/// The design evaluation. Same value as `evaluate_with(game, &Weights::DEFAULT)`, using a
/// per-thread cache of per-board terms.
pub fn evaluate(game: &Game) -> i32 {
    // The cache assumes every waiting percentage is 100, which holds with no waiting discount.
    if Weights::DEFAULT.pocket_wait != 0 {
        return evaluate_with(game, &Weights::DEFAULT);
    }
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("popcnt") {
            // SAFETY: the CPU supports POPCNT, checked just above.
            return unsafe { evaluate_default_cached_popcnt(game) };
        }
    }
    evaluate_default_cached(game)
}

/// The design evaluation without the cache.
pub fn evaluate_uncached(game: &Game) -> i32 {
    evaluate_with(game, &Weights::DEFAULT)
}

/// Baseline for matches: material only, pockets counted in full.
pub fn evaluate_material(game: &Game) -> i32 {
    let [a, b] = &game.boards;
    let count = |board: &Crazyhouse, color: Color| -> i32 {
        [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen]
            .iter()
            .map(|&role| {
                let piece = Piece { color, role };
                let n = board.board().by_piece(piece).count() as i32
                    + board.pockets().map_or(0, |p| p[piece] as i32);
                n * value(role)
            })
            .sum()
    };
    (count(a, Color::White) + count(b, Color::Black)) - (count(a, Color::Black) + count(b, Color::White))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::START_FEN;

    fn drop_threat_part(fen_a: &str) -> i32 {
        let g = Game::from_fens(fen_a, START_FEN).unwrap();
        evaluate_with(&g, &Weights::DEFAULT) - evaluate_with(&g, &Weights { drop_threat: 0, ..Weights::DEFAULT })
    }

    fn danger_part(fen_a: &str, w: Weights) -> i32 {
        let g = Game::from_fens(fen_a, START_FEN).unwrap();
        evaluate_with(&g, &w) - evaluate_with(&g, &Weights { safe_checks: 0, boxed_king: 0, ..Weights::DEFAULT })
    }

    #[test]
    fn safe_knight_drop_checks() {
        let sc = Weights { safe_checks: 100, ..Weights::DEFAULT };
        // King g1: knight check squares e2 f3 h3; the g2 pawn covers f3 and h3, e2 is safe.
        let fen = "4k3/8/8/8/8/8/5PPP/6K1[n] w - - 0 1";
        assert!(danger_part(fen, sc) < 0, "knight drop check counted");
        // Without the knight in hand nothing changes.
        assert_eq!(danger_part("4k3/8/8/8/8/8/5PPP/6K1 w - - 0 1", sc), 0);
        // King on e1, knight squares d3 f3 c2 g2 all defended by pawns and a rook on 2nd rank.
        let covered = "4k3/8/8/8/8/2PPPP2/2R3R1/4K3[n] w - - 0 1";
        assert_eq!(danger_part(covered, sc), 0, "no safe knight check");
        // White's knight in hand does not endanger White.
        assert!(danger_part("4k3/8/8/8/8/8/5PPP/6K1[N] w - - 0 1", sc) > 0);
    }

    #[test]
    fn safe_line_drop_checks() {
        let sc = Weights { safe_checks: 100, ..Weights::DEFAULT };
        // Open diagonal f2-a7 from g1: a black bishop drop on it gives check.
        assert!(danger_part("4k3/8/8/8/8/8/6PP/6K1[b] w - - 0 1", sc) < 0);
        // f2 and h2 close both diagonals: no bishop check square.
        assert_eq!(danger_part("4k3/8/8/8/8/8/5PPP/R5K1[b] w - - 0 1", sc), 0);
    }

    #[test]
    fn boxed_king() {
        let bx = Weights { safe_checks: 0, boxed_king: 100, ..Weights::DEFAULT };
        // King h1 behind g2 h2, g1 covered by the a7 bishop, black rook in hand: Rg1 is a safe
        // drop check and the king has no flight square.
        let boxed = danger_part("4k3/b7/8/8/8/8/6PP/7K[r] w - - 0 1", bx);
        assert!(boxed < 0, "boxed king penalised");
        // Luft h3: the king can go to h2, so no box.
        assert_eq!(danger_part("4k3/b7/8/8/8/7P/6P1/7K[r] w - - 0 1", bx), 0);
    }

    #[test]
    fn pawn_drops_do_not_threaten_the_back_rank() {
        // White king on e1, zone d1 d2 e2 f2 f1 all empty and undefended.
        // Black holds a pawn: only d2, e2, f2 are drop targets.
        assert_eq!(drop_threat_part("4k3/8/8/8/8/8/8/4K3[p] w - - 0 1"), -60);
        // Black holds a knight: all five squares are.
        assert_eq!(drop_threat_part("4k3/8/8/8/8/8/8/4K3[n] w - - 0 1"), -100);
        // White's pocket pieces threaten Black's king, not White's.
        assert_eq!(drop_threat_part("4k3/8/8/8/8/8/8/4K3[N] w - - 0 1"), 100);
    }
}
