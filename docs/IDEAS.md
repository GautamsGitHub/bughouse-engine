# Ideas

Every idea we know of, tried or not. Add a row before starting one, and update it afterwards.

**Status:** *adopted* (on by default), *tried and off* (evidence against, or no useful gain),
*inconclusive* (the evidence does not decide), *not tried*.

**IDs:** M model, S search and selectivity, O move ordering, Q quiescence, T time, P parallel search,
E evaluation, V speed with identical results. IDs are never reused.

Elo ranges are 95%. A match of 60 pairs resolves only about ±45 Elo.

**Lesson so far:** since graded reductions and late-move pruning (S-03), reaching a depth faster has
not become visible strength. S-08 was 1.65x faster to depth 7 and its two matches disagreed in sign.
Speedups with identical results have been the safe wins.

## Not tried, most promising first

| Rank | ID | Idea | Why this rank | Source | Next step |
|---|---|---|---|---|---|
| 1 | T-01 | Use the root result of an iteration that ran out of time | Each depth takes several times as long as the one before, so much of the time is spent on an iteration whose result is thrown away. No pruning risk. | our notes; standard technique | Keep the best root move once the first move of the new depth has finished; play a match at fixed time |
| 2 | S-10 | Prune or reduce late quiet moves with bad history sooner | Aims at depth-1 nodes that never cut off, where most nodes are ([O-02](experiments/O-02-move-ordering.md)) | our measurements | Option for S-03; check drop tactics first |
| 3 | Q-08 | Smaller quiescence below depth-1 nodes | Same target: quiescence was 56% of nodes at depth 7 | our measurements | Measure which quiescence moves ever change a depth-1 result |
| 4 | P-04 | Simplified ABDADA: threads share the tree and put off moves another thread is searching | Splits work inside the tree, which root splitting cannot. Deferred moves must keep their original index for S-03. A big change. | [research](research/parallel-search.md), Tom Kerrigan | Build behind an option; judge by time to depth, then one match |
| 5 | O-04 | Better ordering at ply-1 nodes that refute root moves | 77% of the work there comes before the refuting move, but these nodes are only 5.6% of the total | our measurements | Try the previous refutation of each root move first |
| 6 | S-11 | Reduce quiet moves on the board where nothing is happening | Fits two-board play, but a quiet board can matter through its pockets | our notes | Define "quiet board" by available checks and captures |
| 7 | S-12 | Reduce less at the first node of a same-team pair, or limit S-08 to quiet boards | Might rescue S-08, but its cheap version (`pairquiet`) did not help | [S-08](experiments/S-08-pair.md) | Only with a larger match budget |
| 8 | E-11 | "Virtual" drop checks: count checks by pieces the enemy does not hold yet | Specific to bughouse, but E-09, which it extends, was not a clear win | [Fairy-Stockfish](SOURCES.md) | Test together with E-09 |
| 9 | E-12 | Drop mobility: a bonus for safe squares to drop on | Small expected effect | [Fairy-Stockfish](SOURCES.md) | `ablate`, 150 pairs or more |
| 10 | E-13 | Bonus for pieces near the king | Probably too small to measure with our match sizes | [Fairy-Stockfish](SOURCES.md) | None planned |
| 11 | S-14 | Compute the static score for futility only when first needed | Makes S-05 cheaper, but S-05 has little to give | our notes | Only if S-05 is retried |
| 12 | P-06 | Keep threads alive between depths; start the next depth early | At most about 1.05x (our estimate) | our notes | None planned |
| 13 | P-05 | Split points inside alpha-beta (YBWC) | Several hundred lines, and awkward with same-team pairs. P-04 looks cheaper. | [research](research/parallel-search.md) | None planned |
| 14 | E-14 | Neural evaluation | Probably the largest gain in the long run (our opinion), but a separate project | [research](research/bughouse-strategy.md) | None planned |

**Planned, but not a strength idea:** T-02, real UCI time control. `go` ignores `wtime` and `btime`, and
stops at depth 3 unless a depth is given.

**Available, off by default:** M-02, [Delay timing](experiments/M-02-delay-timing.md) (`Timing::Delay`): a fixed
time per move with either board playable, or no clock and teams taking turns. Same average depth as `sym` in 10 s. Strength not tested. Next:
real games, then M-03, a time bank (not tried).

**Considered and rejected without a test:**
- S-13, null-move pruning: passing is not free in bughouse, and the shogi-engine author H.G. Muller
  reports that useless drops score below a null move.
- E-15, penalties for pointless drops that depend on the path: they conflict with the transposition
  table.

## Adopted

| ID | Idea | Evidence | Next step |
|---|---|---|---|
| M-01 | [Fair turn order (`sym`)](experiments/M-01-seat-order.md) | team 1's share 18% → 48% | none |
| S-01 | [Transposition table, killers, history, PVS](experiments/S-01-search-core.md) | fixed-depth scores unchanged; no match recorded | none |
| S-02 | [Flat late-move reductions](experiments/S-02-flat-lmr.md) | 2.9x fewer nodes; +42 [-24, +111] | replaced by S-03 |
| S-03 | [Graded reductions and late-move pruning](experiments/S-03-graded-lmr-lmp.md) | +147 [+85, +220] | S-10 |
| Q-01 | [Stand-pat with delta pruning](experiments/Q-01-stand-pat.md) | 37-8 in 45 games | none |
| Q-04 | [Checks and evasions in quiescence](experiments/Q-04-checks-and-evasions.md) | tactics 0/7 → 7/7; +64 [+9, +123] under `sym` | none |
| E-01 | [Hand-written evaluation](experiments/E-01-eval-ablation.md) | +215 ± 49 over material only | none |
| E-02 | [Pocket pieces at full value](experiments/E-01-eval-ablation.md) | +44 ± 36, then +35 ± 33 on fresh openings | none |
| V-01 | [Shared attack maps in the evaluation](experiments/V-01-eval-rewrite.md) | 3.1x faster evaluation, identical | none |
| V-02 | [Cheaper `push`, link-time optimisation](experiments/V-02-push-and-build.md) | 1.45x nodes per second, identical | decide on `target-cpu=native` |
| V-03 | [Direct capture and check generators](experiments/V-03-direct-generators.md) | 1.21x faster to depth 7, identical | none |
| V-04 | [Per-board evaluation cache](experiments/V-04-eval-cache.md) | 1.34x faster to depth 7, identical | none |
| P-01 | Root splitting across threads (the original design) | 2.16x at 4 threads, depth 7 | P-04 |

## Tried and off

| ID | Idea | Option or tag | Evidence | Next step |
|---|---|---|---|---|
| S-04 | [Check extension](experiments/S-04-check-extension.md) | `checkext` | 2.5x the nodes; finds the hardest mate later | none |
| O-01 | [Quiet checks ordered early](experiments/S-04-check-extension.md) | `checkorder` | no faster; finds the hardest mate later | none |
| S-05 | [Futility pruning](experiments/S-05-futility-and-tuning.md) | `futility` | safe margins save no time worth having | see S-14 |
| S-06 | [Reverse futility](experiments/S-05-futility-and-tuning.md) | `rfp` | misses a drop tactic; 35-42 in a stopped match | none |
| S-07 | [Tighter reduction and pruning settings](experiments/S-05-futility-and-tuning.md) | `lmp1`, `lmp2`, `lmp3`, `lmrdiv` | finds the hardest mate later | none |
| S-09 | [Report only iterations of one parity](experiments/Q-05-turn-order-blind-spot.md) | `parity` | -58 [-104, -15] under `skew` | none; no effect under `sym` |
| O-02 | [Countermoves](experiments/O-02-move-ordering.md) | tag `exp/O-02-move-ordering` | 5-7% more nodes | none |
| O-03 | [Losing captures sorted later](experiments/O-02-move-ordering.md) | tag `exp/O-02-move-ordering` | 0-5% fewer nodes | none |
| Q-03 | [Skip obviously losing captures](experiments/Q-01-stand-pat.md) | `qsee` | finds the hardest mate at depth 12, not 9 | none |
| Q-06 | [Full exchange evaluation in quiescence](experiments/Q-06-see-and-table.md) | `see` | under 10% faster | cheap to retry with S-10 or Q-08 |
| Q-07 | [Transposition table in quiescence](experiments/Q-06-see-and-table.md) | `qtt` | no faster | none |
| P-03 | [Helpers on the first root move](experiments/P-03-pv-help.md) | tag `exp/P-03-pv-help` | 1.05-1.10x at 4 threads | none |
| E-05 | [Taper each board separately](experiments/E-05-eval-tuning.md) | `phase_board` | -14 ± 26 | none |
| E-06 | [Mobility at 150% or 200%](experiments/E-05-eval-tuning.md) | `mobility` | +7 ± 33, -5 ± 29 | none |

## Inconclusive

| ID | Idea | Option or tag | Evidence | Next step |
|---|---|---|---|---|
| S-08 | [Prune harder in same-team pairs](experiments/S-08-pair.md) | `pair` | +35 [-27, +99] at 80 ms; -56 [-129, +12] at 130 ms | needs several hundred pairs |
| P-02 | [Lazy SMP](experiments/P-02-lazy-smp.md) | tag `exp/P-02-lazy-smp` | -47 [-106, +10]: probably worse | P-02b with voting or more varied helpers |
| Q-02 | [Pass-aware stand-pat](experiments/Q-01-stand-pat.md) | `qpass`, `qlite` | no result was recorded | measure under `sym` |
| Q-05 | [Make every last move get its reply](experiments/Q-05-turn-order-blind-spot.md) | `qreply` | -23 [-69, +22] under `skew` | low priority: `sym` fixed the bias |
| E-03 | [Compressed piece values](experiments/E-03-piece-values.md) | `values=` | +31 ± 35 and +12 ± 48 | 200 pairs or more under `sym`; also try 100:250:250:300:500 |
| E-04 | [King danger at 200%](experiments/E-01-eval-ablation.md) | `king_danger=200` | +24 ± 40 | retest with more pairs |
| E-07 | [Count pocket pieces in king danger](experiments/E-05-eval-tuning.md) | `drop_danger` | +21 ± 20 pooled over 300 pairs | best evaluation candidate: test with the engine's own search under `sym` |
| E-08 | [Pocket pieces worth more than on the board](experiments/E-08-drop-terms.md) | `pocket_bonus` | -23 ± 42 | none planned |
| E-09 | [Safe drop checks in king danger](experiments/E-08-drop-terms.md) | `safe_checks` | +12 ± 36 pooled over 120 pairs | test with E-07 |
| E-10 | [Boxed-in king](experiments/E-08-drop-terms.md) | `boxed_king` | +41 ± 40 together with E-09, which alone gave +53 ± 46 | test with E-09 |
