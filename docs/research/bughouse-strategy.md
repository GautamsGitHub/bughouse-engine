# Bughouse strategy vs. this engine: biggest gaps

Research notes written on 2026-12-21, before any of these ideas were tried. Line numbers refer to
`src/eval.rs` and `src/search.rs` at commit 7932a69. Expected gains are guesses, not measurements; for
what happened, see [IDEAS.md](../IDEAS.md). Citations were checked and corrected on 2026-12-22.

## Summary: top recommendations, ranked by expected gain per effort

| # | Idea | Effort | Expected gain | Confidence |
|---|------|--------|---------------|------------|
| 1 | **Compressed piece values** taken from tuned crazyhouse Stockfish: `values=100:300:300:415:590` | none (the option already exists) | +20 to +40 Elo | medium. The earlier test of 100:300:300:450:800 already scored +31 ± 35 |
| 2 | **Safe-check term:** count the empty squares the enemy could drop a checking piece on (knight first), plus board-piece checks, in `king_danger` | ~40 lines in eval.rs | +30 to +60 Elo | medium. This is the central drop-specific king-safety term in both crazyhouse Stockfish forks; we have nothing like it |
| 3 | **Checking drops at the first quiescence ply,** on top of `qevasion` (turn `qevasion` on first: an early test scored +70 over 51 games, with no range or conditions recorded) | ~20 lines in search.rs | +20 to +50 Elo, plus mates found sooner | medium |
| 4 | **Premium for pieces in the pocket** (110–120% of board value), the opposite of the old waiting discount | 1–3 lines | +0 to +25 Elo | low to medium |
| 5 | **"Boxed king" (no flight squares) term,** with a safe drop check or a drop on an empty king-zone square | ~15 lines, next to #2 | +10 to +30 Elo | low to medium |

Suggested order: #1 is free, so test it now. Then do #2 and #5 together (one function), then #3. #4 is a one-line follow-up.

---

## 1. Piece values are chess values; drop games compress them

**Gap.**
- `VALUES = [100, 320, 330, 500, 900]` (eval.rs:85). These standard values drive the material term (`side_terms`, eval.rs:250-264). Search uses its own copy in `victim_value` (search.rs:473-483) for move ordering and delta pruning.
- Every drop-game source says the range is compressed. Pieces in hand are equally mobile, so weak pieces are worth relatively more. Rooks do little on the cramped bughouse board, and queens are exposed.
- Tuned crazyhouse Stockfish (multi-variant Stockfish, SPSA-tuned) uses P 149, N 447, B 450, R 619, Q 878 (midgame). With the pawn at 100 that is **N 300, B 302, R 415, Q 589**.
- Common bughouse folklore is P 1, N 2, B 2, R 2, Q 4. "Quantity beats quality": two pieces are slightly better than a queen.
- Our measured hint: 100:300:300:450:800 scored +31 ± 35 alone ([results](../../results/ablation-d3-standpat.txt)). It was not adopted because it added nothing on top of pocket_wait=0 (+31 vs +35, the same noise band). The tuned crazyhouse rook and queen are lower still.

**Source(s).**
- Multi-variant Stockfish piece values: https://github.com/ddugovic/Stockfish/blob/8a59ec9844987ca493106465de9029b6ec59b574/src/types.h (`PawnValueMgHouse = 149`, etc.)
- https://www.chess.com/blog/Sorsi/weak-and-strong-pieces-in-bughouse (N/B/R = 2, Q = 4; quantity beats quality)
- https://www.chess.com/blog/23Dragons/bughouse-tips-tricks-bughouse-part-ii (rooks weak, queen close to a bishop)
- https://www.unix-ag.uni-kl.de/~chess/gicshelp/node170.html (old server help file: Q 10, N 7, R 4, B 2, P 1)
- https://en.wikipedia.org/wiki/Bughouse_chess (pieces in reserve have the same mobility; the pawn gains importance)

**Expected effect.**
- +20 to +40 Elo.
- Cause: fewer "trade two minors for a rook" errors and fewer greedy queen raids, since the engine stops valuing the queen at nine pawns.
- Risk: positional terms are absolute centipawns, so compressing values makes them relatively larger. A rough way to tell whether it was the ratio or the scale: also test the same ratio scaled up, 125:375:375:520:740.

**Affected files.** eval.rs `VALUES` / `Weights::values`. If adopted, also search.rs `victim_value` (ordering and delta pruning: the 2×victim margin becomes slightly too generous for rooks and queens, which is harmless).

**Cheap test.** No code needed:
```
ablate openings/balanced1000.txt 60 3 6 300 \
  default,values=100:300:300:415:590/default \
  default,values=100:250:250:300:500/default --standpat
```
- 60 pairs is enough to see a +40 effect at roughly 1.5σ.
- Also look at about 5 positions where the engine plays queen-for-two-minors or rook-for-minor-plus-pawn, and check that the chosen move flips.

---

## 2. No "safe check" term: we only look at the 8 squares next to the king

**Gap.**
- `king_danger` (eval.rs:374-401) counts three things:
  - enemy attacks on the 8 king-zone squares (`zone_units`);
  - zone squares that are attacked and undefended;
  - `drop_threat`: undefended **empty zone** squares when the enemy holds anything.
- `drop_danger` (eval.rs:407-419, off) adds the enemy pocket contents as attack units.
- None of these sees checks from distance. In particular it misses:
  - **knight drop checks** (the knight squares around the king are never in the 8-square zone);
  - long-range drop checks: a bishop or queen dropped on an open diagonal, a rook on an open file or back rank;
  - pawn drop checks.
- In crazyhouse and bughouse the typical mating attack is a sequence of drop checks. Knight drop checks can't be blocked, and f7/f2-style knight drops fork the king and a rook.
- Both crazyhouse Stockfish forks build their drop-game king safety around **safe checks**:
  - The empty squares from which a held piece would give check, and which the defender does not control, count as checks (`h & dropSafe` added to the knight, bishop, rook and queen check masks).
  - Each counted safe check adds a large `SafeCheck` bonus to the danger (single / multiple, in Stockfish's internal danger units). Multi-variant Stockfish: knight 805 / 1292, rook 1071 / 1886, bishop 650 / 984, queen 730 / 1128. Fairy-Stockfish: knight 803 / 1292, rook 1087 / 1878, bishop 639 / 974, queen 759 / 1132.
  - In multi-variant Stockfish, the crazyhouse coefficient on weak squares around the king is 463 versus 183 in chess. On top of that comes `KingDangerInHand = {79, 16, 200, 61, 138, 152}`: per enemy piece in hand, by type, plus a constant per piece.
- Fairy-Stockfish's evaluation has a bughouse-specific (`two_boards`) block: "virtual drops". A safe drop-check square for a piece the enemy does **not** hold yet still adds `600*500/(500+value)`, because the partner may deliver that piece.

**Source(s).**
- https://github.com/ddugovic/Stockfish/blob/8a59ec9844987ca493106465de9029b6ec59b574/src/evaluate.cpp (KingDangerInHand; drop squares OR'd into the safe-check masks; crazyhouse KingDangerParams)
- https://github.com/fairy-stockfish/Fairy-Stockfish/blob/4779441312a5ddfbee5e340ce46a6b95d23cd421/src/evaluate.cpp (`get_attacks` adds `drop_region & ~pieces` for held pieces; SafeCheck; VirtualCheck = 600 for two_boards)
- https://www.unix-ag.uni-kl.de/~chess/gicshelp/node170.html ("Diagonal weaknesses are prey to dropped pieces"; avoid weak squares next to the king, KB2 above all)

**Proposed term.** A sketch, per king `k` of `color` on a board. Let `safe = !occ & !own.defends`. The definition of `own.defends` already excludes the king, which is the conservative choice.
```
let p = enemy pocket on this board
n_sq = knight_attacks(k) & safe                     // knight drop checks
b_sq = bishop_attacks(k, occ) & safe                // bishop / queen drop checks
r_sq = rook_attacks(k, occ) & safe                  // rook / queen drop checks
p_sq = pawn_attacks(color, k) & safe & !BACKRANKS   // pawn drop checks
checks = (p.knight>0)*cnt(n_sq)*W_N + (p.bishop>0 || p.queen>0)*cnt(b_sq)*W_B
       + (p.rook>0 || p.queen>0)*cnt(r_sq)*W_R + (p.pawn>0)*cnt(p_sq)*W_P
// optional: also board pieces that can move to those squares (enemy knight attacks & n_sq, ...)
```
- Start with weights in **attack units** before the square: N 3, R 3, B 2, Q 2, P 1, capped at about 8. In centipawns that is roughly N 30, R 30, B 20, P 10.
- For multiple checks, count the square set once per type, not once per square.
- Optional "virtual" part (from Fairy-Stockfish): use about 1/3 of the weight when the enemy holds no such piece, because a capture on the other board can supply one. This matters at the horizon, where search can no longer see the handover.
- Everything needed is already in `board_terms`: the attack sets and `occ`. `shakmaty::attacks` has `knight_attacks`, `bishop_attacks`, `rook_attacks` and `pawn_attacks`.
- Cost: about 3 extra slider lookups per king, small next to the mobility loop.

**Expected effect.**
- +30 to +60 Elo is plausible.
- Our evidence:
  - king safety is our strongest term (removing it costs −60 at depth 3);
  - adding pocket contents (drop_danger) gave about +21 even with the narrow zone;
  - the missing piece is *where* drops can land, especially knight squares.
- Confidence: medium. The weight needs one short calibration: try 100% and 50%.

**Affected files.** eval.rs: `king_danger` (new term, with its own `Weights` field, e.g. `safe_checks`) and `board_terms`. Adding a `Weights` field touches the shared `Weights` struct, so announce it to the other work in progress.

**Cheap test.**
- Unit tests, the style already used in eval.rs:526-540:
  1. King e1 with no pawns on f2 or d2, Black holding `[n]`. The term is nonzero, and the knight squares d3 and f3 count.
  2. The same position with White pawns covering those squares. The term is zero.
  3. A white queen on an open diagonal toward g8 with `[b]` in hand. Bishop checks counted.
- Paired match: `ablate ... 60 3 6 300 default,safe_checks=100/default default,safe_checks=50/default --standpat`.
- Positions: about 5 known positions where a knight drop on f7/f2 or e6/e3 forks or mates. Check that static eval moves by more than 50 cp toward the side holding the knight.

---

## 3. Quiescence does not look at checks, and drop checks are the main tactic

**Gap.**
- Main search has **no check extension** (alphabeta, search.rs:558-700). The only check-related logic is that LMR does not reduce moves that give check (search.rs:612-618).
- Quiescence (`quiescence_sp`, search.rs:756-885) searches captures only.
- `qevasion` (off; search.rs:774-794) searches every evasion when the side to move is in check. That is the only place where non-captures, including drops, appear past the horizon.
- So a mating sequence of drop checks that starts at the leaf is invisible: the side with the pocket stands pat. The search also never sees that a quiet drop wins a piece by fork with check.
- Chess Stockfish and the crazyhouse forks generate quiet checks at the first quiescence ply.
- In the TalkChess thread, both H.G. Muller (Shokidoki, a shogi engine) and Daniel Shawul (Nebiyu) search drops last. Shawul also keeps them out of quiescence, though he calls them "very important especially when chasing the king to checkmate" and suggests filtering in good drops such as checks.

**Source(s).**
- https://talkchess.com/viewtopic.php?p=534072 ("Piece drops and horizon effect": drops searched last; one author keeps them out of quiescence)
- https://talkchess.com/viewtopic.php?p=534068 (same thread)
- https://github.com/ddugovic/Stockfish/blob/8a59ec9844987ca493106465de9029b6ec59b574/src/evaluate.cpp (drop checks are treated as real checking moves in eval; its search uses Stockfish's standard quiet-check generation at the first quiescence ply)

**Proposed change.**
1. Make `qevasion` the default, after one confirmation match. An early test scored +70 over 51 games, with no range or conditions recorded.
2. New option `qchecks`. At `qply == 0`, and only if not in check, also search non-capture moves on the mover's board that give check (`child.boards[idx].is_check()`).
   - Drop checks: keep only drops of knight, queen and rook.
   - Board checks: allow all.
   - To limit the explosion: only drops on squares the enemy does not defend, or SEE ≥ 0. The `obviously_losing` idea extended to drops: a drop is losing if the square is attacked and not defended.
   - With `qevasion` on, the reply to the check is searched fully, so mates by drops are found.
3. Optionally, a **check extension** in `alphabeta`: depth +1 when the move gives check. Cap it at 2 per path, or extend only when the checked side has at most 2 legal evasions.
   - Fixed-order caveat: the checked seat moves 1 or 3 plies later, depending on the team. A 1-ply extension does not always reach the evasion. The qevasion + qchecks pair is the simpler fix.
   - The same caveat applies to `qevasion` itself. It tests `game.boards[idx].is_check()` only for the board of the seat to move. A check that is still waiting on the other board is invisible to the stand-pat. This is part of the turn-order problem handled elsewhere, so it is only noted here.

**Expected effect.**
- +20 to +50 Elo on top of qevasion.
- In drop games most decisive tactics are check sequences.
- Node cost: perhaps 1.5–3× quiescence nodes. Measure with `bench search` on positions10.
- Confidence: medium. The node blow-up could eat the gain at fixed movetime, so test at movetime as well as at fixed depth.

**Affected files.** search.rs: `Options` (new flag `qchecks`), `quiescence_sp`, and optionally `alphabeta` for the extension. Also a tactical test in tests/quiescence.rs.

**Cheap test.**
1. Tactics: 5–10 positions with mate in 1–2 by drop checks, e.g. a back-rank rook drop, a smothered-mate knight drop, or Q drop + N drop.
   - Count solutions at depth 2–3, with and without the option.
   - Expect the solve rate to rise clearly, for example 3/10 → 8/10.
2. Match: `bench match openings/balanced1000.txt 100 <ms> 6 300 qevasion,qchecks qevasion`. That is 50 pairs at a short fixed movetime, so the node cost is included.

---

## 4. Pocket pieces may be worth *more* than board pieces

**Gap.**
- Pocket pieces are counted at 100% (`pocket_wait=0`). Pocket pawns get only 90% (`pocket_pawn`, eval.rs:252).
- The old waiting-time discount was clearly harmful: +40 ± 25 pooled when removed.
- Drop-game folklore goes further: "A knight in the hand is worth two on the board". Pieces in hand can go to any empty square, including straight next to a king, and they keep both attack and defence options open.
- Crazyhouse Stockfish adds per-piece in-hand danger (`KingDangerInHand`). Fairy-Stockfish adds a drop-mobility bonus of S(10,10) per safe drop square in the enemy half.
- Our 90% pocket-pawn discount runs against the "pawns gain importance in reserve" point. Pawn drops plug holes and fork pieces.

**Source(s).**
- https://www.unix-ag.uni-kl.de/~chess/gicshelp/node170.html ("A knight in the hand is worth two on the board"; keep pieces in reserve)
- https://en.wikipedia.org/wiki/Bughouse_chess
- https://github.com/fairy-stockfish/Fairy-Stockfish/blob/4779441312a5ddfbee5e340ce46a6b95d23cd421/src/evaluate.cpp (DropMobility)

**Expected effect.**
- 0 to +25 Elo.
- Cause: it should stop the engine from dropping pieces aimlessly. The TalkChess thread describes weaker shogi engines that waste tempo with pointless drops, which also pushes threats past the horizon.
- Confidence: low to medium, since part of this effect may already come from #2.

**Affected files.** eval.rs `side_terms` material block (eval.rs:250-264). A new percent `pocket_bonus` (e.g. 110) and `pocket_pawn` at 0 so pawns count at 100%.

**Cheap test.** `ablate ... 60 3 6 300 default,pocket_pawn=0/default default,pocket_pawn=0,pocket_bonus=115/default --standpat`.

---

## 5. Boxed-in king with drops in hand (mate threat)

**Gap.**
- Classic bughouse mates are back-rank rook or queen drops, and knight drops against a king boxed in by its own pawns and pieces.
- Our eval rewards shelter pawns (`shelter`, eval.rs:358-362) and has no notion of flight squares. A castled king behind f2/g2/h2, with Black holding a rook, scores as *safe* when it is often mated in one.
- Fairy-Stockfish's bughouse block adds a large mate-threat bonus (+2000 danger units) when the king has no safe flight square while drop checks exist.
- The old server guide says castling is "generally bad" for the same reason: it takes away the king's escape squares.

**Source(s).**
- https://github.com/fairy-stockfish/Fairy-Stockfish/blob/4779441312a5ddfbee5e340ce46a6b95d23cd421/src/evaluate.cpp (virtual drop loop: no safe flight squares → kingDanger += 2000)
- https://www.unix-ag.uni-kl.de/~chess/gicshelp/node170.html

**Proposed term.** In `king_danger`:
```
flights = king_attacks(k) & !own_pieces & !enemy.attacks
if flights == 0 and (safe drop check exists for a held piece, from #2):
    attack_units += 4   (or a flat 60-100 cp)
```

**Expected effect.**
- +10 to +30 Elo.
- It overlaps with #2 and with search, which finds mate-in-1 drops when quiescence includes checks (#3).
- Confidence: low to medium. It is most useful at the horizon.

**Affected files.** eval.rs `king_danger`.

**Cheap test.**
- Unit test: king on g1 behind pawns f2/g2/h2, a Black rook in the pocket, back rank empty. The penalty applies. After h3 (luft) it does not.
- Match together with #2, as one variant.

---

## Smaller notes (not worth a separate run unless convenient)

- **Bishop pair (eval.rs:293-296).** In bughouse, bishops arrive by drop and several sources praise multi-bishop batteries. A 30/50 pair bonus is probably harmless but not meaningful. Leave it.
- **Rook on open file (eval.rs:302-306).** Sources agree rooks do little on the board in bughouse. Leave the term; the values change in #1 matters more.
- **Endgame terms.** "Rarely are endgames seen in bughouse". This matches phase_board giving nothing. Don't spend effort on the eg half of the taper.
- **Trades across boards** ("material you give to the opponent's partner"):
  - Captured material goes to the capturer's partner. The material sum is therefore neutral for equal trades, and that is correct.
  - What strong players weigh is *which board's king is weaker*. A trade on board A hands one piece to each player on board B, and that helps whoever is attacking there.
  - The eval already captures this when pocket pieces feed the king-danger formula, which squares the attack units. That is exactly what `drop_danger` and #2 do.
  - So no separate "trade" term is needed: enabling `drop_danger` (+21 ± 20) and adding #2 is the concrete form of this principle.

## Considered but not recommended

- **Null-move pruning.** Already rejected in the search.rs header, correctly. Passing is not free here, and H.G. Muller reports that useless drops score *below* a null move, which breaks the null-move assumption.
- **Path-dependent penalties for pointless drops** (the TalkChess proposal). They conflict with the TT, and #4 handles the same effect statically.
- **Drop move ordering changes.** Drops already sort after board quiet moves on history ties (search.rs:549-551), which is what Nebiyu and Shokidoki do. Little to gain.
- **Extended king zone / king_danger 200%.** Already tested (+24 ± 40, not significant). #2 targets the specific missing squares instead.
- **Sitting, stalling, clock tactics and partner communication.** These have no translation in a fixed-order game beyond what search already sees.
- **KingProximity** (Fairy-Stockfish: S(2,6) per square of distance from own king in drop games). Too small to measure with tens of games.
- **Neural evaluation (CrazyAra / NNUE).** It would be the real long-term answer, but far outside "easy wins".
