//! Hand-written evaluation, positive when team 1 is ahead (centipawns).
//!
//! Every positional term has a weight in percent (100 = as designed, 0 = off), so variants can be
//! tested by ablation. Terms: tapered middlegame/endgame scores, pawn structure, bishop pair, rook
//! files, mobility, centralisation, king shelter, king danger (vulnerable squares), and pocket
//! pieces discounted by how many plies until their holder can drop them.

use shakmaty::{attacks, variant::Crazyhouse, Bitboard, Color, Piece, Position, Role, Square};

use crate::game::{Game, SEATS};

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

fn rank_of(sq: Square, color: Color) -> i32 {
    let r = u32::from(sq) as i32 / 8;
    if color == Color::White {
        r
    } else {
        7 - r
    }
}

/// Distance from the centre: 0 on the four central squares, 3 in a corner.
fn centre_distance(sq: Square) -> i32 {
    let f = file_of(sq);
    let r = u32::from(sq) as i32 / 8;
    (2 * f - 7).abs().max((2 * r - 7).abs()) / 2
}

/// Percent of a pocket piece's value counted, by plies until the holder's next turn (0..=3).
const WAIT_PERCENT: [i32; 4] = [100, 100, 90, 80];

/// Terms for one colour on one board. Returns (middlegame, endgame) and the phase contribution.
fn side_score(board: &Crazyhouse, color: Color, wait_pct: i32, w: &Weights) -> (Score, i32) {
    let mut mg = 0;
    let mut eg = 0;
    let mut phase = 0;
    let bd = board.board();
    let occ = bd.occupied();
    let own = bd.by_color(color);
    let enemy_pawns = bd.by_piece(Piece { color: !color, role: Role::Pawn });
    let own_pawns = bd.by_piece(Piece { color, role: Role::Pawn });
    let pockets = board.pockets();

    // Material: board pieces at full value, pocket pieces discounted by waiting time.
    for role in [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen] {
        let piece = Piece { color, role };
        let on_board = bd.by_piece(piece).count() as i32;
        let in_pocket = pockets.map_or(0, |p| p[piece] as i32);
        let pct = if role == Role::Pawn { scale(90, w.pocket_pawn) + (100 - w.pocket_pawn) } else { 100 };
        let pct = scale(pct, 100) * scale(wait_pct, 100) / 100;
        let v = value_in(&w.values, role);
        let pocket_value = in_pocket * v * pct / 100;
        mg += on_board * v + pocket_value;
        eg += on_board * v + pocket_value;
        phase += on_board * phase_weight(role);
    }

    // Centralisation and mobility.
    for sq in bd.by_piece(Piece { color, role: Role::Knight }) {
        let mob = (attacks::knight_attacks(sq) & !own).count() as i32;
        mg += scale(4 * mob, w.mobility) - scale(4 * centre_distance(sq), w.centre);
        eg += scale(4 * mob, w.mobility) - scale(2 * centre_distance(sq), w.centre);
    }
    let bishops = bd.by_piece(Piece { color, role: Role::Bishop });
    for sq in bishops {
        let mob = (attacks::bishop_attacks(sq, occ) & !own).count() as i32;
        mg += scale(5 * mob, w.mobility) - scale(2 * centre_distance(sq), w.centre);
        eg += scale(4 * mob, w.mobility) - scale(centre_distance(sq), w.centre);
    }
    if bishops.count() >= 2 {
        mg += scale(30, w.bishop_pair);
        eg += scale(50, w.bishop_pair);
    }
    for sq in bd.by_piece(Piece { color, role: Role::Rook }) {
        let mob = (attacks::rook_attacks(sq, occ) & !own).count() as i32;
        mg += scale(2 * mob, w.mobility);
        eg += scale(3 * mob, w.mobility);
        let file_mask = Bitboard::from_file(file_of(sq).try_into().unwrap());
        if (own_pawns & file_mask).is_empty() {
            let bonus = if (enemy_pawns & file_mask).is_empty() { 20 } else { 10 };
            mg += scale(bonus, w.rook_files);
        }
    }
    for sq in bd.by_piece(Piece { color, role: Role::Queen }) {
        let mob = (attacks::queen_attacks(sq, occ) & !own).count() as i32;
        mg += scale(mob, w.mobility);
        eg += scale(2 * mob, w.mobility);
    }

    // Pawn structure: passed, doubled, isolated.
    for sq in own_pawns {
        let f = file_of(sq);
        let r = rank_of(sq, color);
        let blockers = enemy_pawns & pawns_ahead(f, r, color);
        if blockers.is_empty() {
            mg += scale(10 + 5 * r, w.passed);
            eg += scale(20 + 15 * r, w.passed);
        }
        if (own_pawns & adjacent_files(f)).is_empty() {
            mg -= scale(10, w.structure);
            eg -= scale(15, w.structure);
        }
    }
    for f in 0..8 {
        let on_file = (own_pawns & Bitboard::from_file(f.try_into().unwrap())).count() as i32;
        if on_file > 1 {
            mg -= scale(10 * (on_file - 1), w.structure);
            eg -= scale(20 * (on_file - 1), w.structure);
        }
    }

    // King shelter in the middlegame.
    if let Some(king) = bd.king_of(color) {
        let f = file_of(king);
        let mut shelter = 0;
        for nf in (f - 1)..=(f + 1) {
            if !(0..8).contains(&nf) {
                continue;
            }
            for sq in own_pawns & Bitboard::from_file(nf.try_into().unwrap()) {
                let r = rank_of(sq, color) - rank_of(king, color);
                if (1..=2).contains(&r) {
                    shelter += 1;
                }
            }
        }
        mg += scale(10 * shelter, w.shelter);
    }
    mg -= king_danger(board, color, w);

    ((mg, eg), phase.min(MAX_PHASE))
}

/// Vulnerable squares around `color`'s king, as a penalty in centipawns.
///
/// A king-zone square is vulnerable when the enemy attacks it and none of our pieces defend it.
/// The king does not defend itself. When the enemy holds pieces in its pocket on this board, an
/// undefended empty zone square is a drop target even if nothing attacks it yet.
fn king_danger(board: &Crazyhouse, color: Color, w: &Weights) -> i32 {
    let bd = board.board();
    let Some(king) = bd.king_of(color) else {
        return 0;
    };
    let occ = bd.occupied();
    let enemy = !color;
    let king_piece = bd.by_piece(Piece { color, role: Role::King });
    let (enemy_pawn_drops, enemy_piece_drops): (i32, i32) = board.pockets().map_or((0, 0), |p| {
        let pawns = p[Piece { color: enemy, role: Role::Pawn }] as i32;
        let pieces = [Role::Knight, Role::Bishop, Role::Rook, Role::Queen]
            .iter()
            .map(|&r| p[Piece { color: enemy, role: r }] as i32)
            .sum();
        (pawns, pieces)
    });
    // Squares the enemy can drop on: pawns cannot be dropped on the first or last rank.
    let droppable = if enemy_piece_drops > 0 {
        !occ
    } else if enemy_pawn_drops > 0 {
        !occ & !Bitboard::BACKRANKS
    } else {
        Bitboard::EMPTY
    };

    let mut attack_units = 0;
    let mut vulnerable = 0;
    let mut drop_targets = 0;
    for sq in attacks::king_attacks(king) {
        let attackers = bd.attacks_to(sq, enemy, occ).count() as i32;
        let defenders = (bd.attacks_to(sq, color, occ) & !king_piece).count() as i32;
        attack_units += attackers;
        if defenders == 0 {
            if attackers > 0 {
                vulnerable += 1;
            }
            if droppable.contains(sq) {
                drop_targets += 1;
            }
        }
    }
    let attack = scale(2 * attack_units * attack_units + 12 * vulnerable, w.king_danger);
    let drops = scale(20 * drop_targets, w.drop_threat);
    (attack + drops).min(800)
}

/// Squares on the same or adjacent files at a higher rank than `rank` for `color`.
fn pawns_ahead(f: i32, rank: i32, color: Color) -> Bitboard {
    let mut mask = Bitboard::EMPTY;
    for nf in (f - 1)..=(f + 1) {
        if !(0..8).contains(&nf) {
            continue;
        }
        let file = Bitboard::from_file(nf.try_into().unwrap());
        for r in (rank + 1)..8 {
            let rr = if color == Color::White { r } else { 7 - r };
            mask |= file & Bitboard::from_rank(rr.try_into().unwrap());
        }
    }
    mask
}

fn adjacent_files(f: i32) -> Bitboard {
    let mut mask = Bitboard::EMPTY;
    for nf in [f - 1, f + 1] {
        if (0..8).contains(&nf) {
            mask |= Bitboard::from_file(nf.try_into().unwrap());
        }
    }
    mask
}

/// Team 1 (A-White + B-Black) minus team 2 (A-Black + B-White), in centipawns, with weights.
pub fn evaluate_with(game: &Game, w: &Weights) -> i32 {
    let [a, b] = &game.boards;
    let phase_now = game.phase as i32;
    let wait = |board: usize, color: Color| {
        let idx = SEATS.iter().position(|&s| s == (board, color)).unwrap() as i32;
        let pct = WAIT_PERCENT[((idx - phase_now).rem_euclid(4)) as usize];
        // Scale the discount, not the percent: weight 0 means no discount.
        100 - scale(100 - pct, w.pocket_wait)
    };

    let parts = [
        (side_score(a, Color::White, wait(0, Color::White), w), 1),  // A-White: team 1
        (side_score(b, Color::Black, wait(1, Color::Black), w), 1),  // B-Black: team 1
        (side_score(a, Color::Black, wait(0, Color::Black), w), -1), // A-Black: team 2
        (side_score(b, Color::White, wait(1, Color::White), w), -1), // B-White: team 2
    ];

    let mut mg = 0;
    let mut eg = 0;
    let mut phase = 0;
    for ((score, p), sign) in parts {
        mg += sign * score.0;
        eg += sign * score.1;
        phase += p;
    }
    let phase = phase.min(MAX_PHASE);
    (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE
}

/// The design evaluation.
pub fn evaluate(game: &Game) -> i32 {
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
