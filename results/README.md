# Results

These are **historical records**. They may not replay with current code, and older files may use a
different format from what we record now. Do not convert them or edit their numbers. Only references
to commits, moved files and deleted branches have been updated.

For what each result means, start with [docs/IDEAS.md](../docs/IDEAS.md).

## Before you compare two results

- **Turn order.** The default changed from `skew` (called CUR in older files) to `sym` on 2026-12-21,
  in commit 2a4fd43. `sym` needs about 3x the nodes per depth. Depths, node counts and Elo do not
  carry over.
- **Openings.** `openings/balanced1000.txt` was generated under `skew`; `balanced1000-sym.txt`, under
  `sym`, has been the set for new matches since commit b5b1145. Some `sym` matches still used the
  older file. The new set was made with `genopen 1000 20261222 8 24`: 8 to 24 random plies, kept if a
  depth-2 material search scores them within 120 centipawns.
- **Defaults.** "default" means the default at that commit. Changes that matter: `pocket_wait` off
  (83b58f7), stand-pat quiescence (668a444), flat reductions (1610ac4), checks and
  evasions in quiescence (2b2dc9a), graded reductions and pruning (e742604). `pair` was the
  default only from 0a817c2 until d35de27.
- **Search used.** Files made with `ablate --standpat` use a small reference search at fixed depth, not
  the engine's search.
- **Speed.** At a fixed time per move, a faster engine searches deeper. Speed changed in 6653855
  (evaluation), 05efb09, dfffd6e and 83c5041.
- **Statistics.** 60 pairs resolve only about ±45 Elo. Ranges are 95%.

To replay a result, check out its commit and run the command in the file.

## Files

Dates are 2026. "Commit" is the code that was measured, as far as we can tell. Hardware was not
recorded; it was presumably always the same machine: an AMD Ryzen 5 5625U laptop
(6 cores, 12 threads) running Linux under WSL2 with about 3.6 GB of RAM available to it. As a yardstick, `bench detail bench/positions10.txt 7 1` took about 2.1 s there at
commit 83c5041 (4.33 million nodes, about 2 million per second on one thread).

| File | Date | Commit | Turn order | Openings or positions | Page |
|---|---|---|---|---|---|
| `ablation-d2-engine.txt`, `.games.tsv` | 21 Dec | search of 05a6188; evaluation before the pawn-drop fix | skew | balanced1000, 1-300 | [E-01](../docs/experiments/E-01-eval-ablation.md) |
| `ablation-d3-standpat*.txt`, `.games.tsv` | 21 Dec | *unknown*, before 83b58f7 | skew | balanced1000, 1-100 and 501-600 | [E-01](../docs/experiments/E-01-eval-ablation.md) |
| `eval-tuning-d3*` | 21 Dec | f69e652 | skew | balanced1000, 1-150 and 501-650 | [E-05](../docs/experiments/E-05-eval-tuning.md) |
| `eval-quickwins*` | 21 Dec | evaluation defaults of 7932a69, new terms from 11b2012 | skew | balanced1000, 1-60 and 501-560 | [E-08](../docs/experiments/E-08-drop-terms.md) |
| `turnorder.txt` | 21 Dec | e16c64b; its first version was not committed | skew | balanced1000 | [Q-05](../docs/experiments/Q-05-turn-order-blind-spot.md) |
| `speed.txt` | 21 Dec | c043808 to b7599c3 | skew | positions10 | [V-02](../docs/experiments/V-02-push-and-build.md) |
| `qchecks.txt`, `qchecks*.log` | 21 Dec | 2b2dc9a | skew | balanced1000 | [Q-04](../docs/experiments/Q-04-checks-and-evasions.md) |
| `seatorder.txt`, `seatorder-*.log` | 21 Dec | 4d4dc3e | all three | balanced1000, filtered | [M-01](../docs/experiments/M-01-seat-order.md) |
| `depth-baseline.txt` | 21 Dec | 08e2f14 | sym | positions10 | [S-03](../docs/experiments/S-03-graded-lmr-lmp.md) |
| `depth-selectivity.txt` | 21 Dec | ac4683a | sym | positions10; balanced1000 | [S-03](../docs/experiments/S-03-graded-lmr-lmp.md) |
| `thread-scaling.txt` | 21 Dec | 0e54290 (tag `exp/P-03-pv-help`) | sym | positions10 | [P-03](../docs/experiments/P-03-pv-help.md) |
| `lazy-smp.txt` | 22 Dec | a848d2e (tag `exp/P-02-lazy-smp`) | sym | positions10; balanced1000 | [P-02](../docs/experiments/P-02-lazy-smp.md) |
| `qsearch-lean.txt` | 22 Dec | 2b9df68 | sym | positions10 | [V-03](../docs/experiments/V-03-direct-generators.md) |
| `eval-speed.txt` | 22 Dec | a4ca32e | sym | positions10 | [V-04](../docs/experiments/V-04-eval-cache.md) |
| `prune-round2.txt` | 22 Dec | 8f8a798 | sym | positions10; balanced1000 | [S-05](../docs/experiments/S-05-futility-and-tuning.md) |
| `move-ordering.txt` | 22 Dec | 3d97b84 (tag `exp/O-02-move-ordering`) | sym | positions10, positions40 | [O-02](../docs/experiments/O-02-move-ordering.md) |
| `pair-selectivity.txt` | 22 Dec | f07f9c0 | sym | positions10, positions40; balanced1000-sym | [S-08](../docs/experiments/S-08-pair.md) |
| `delay-depth.txt` | 24 Dec | d4a3884 | sym, delay | positions10 | [M-02](../docs/experiments/M-02-delay-timing.md) |
| `delay-mates.txt` | 31 Dec | 63c488f + mate rules | sym, delay | positions10 | [M-02](../docs/experiments/M-02-delay-timing.md) |

Two later matches have no file of their own. Their numbers are in
[S-08](../docs/experiments/S-08-pair.md) (confirmation match) and
[Q-04](../docs/experiments/Q-04-checks-and-evasions.md) (re-check under `sym`).

**Names in old files:** files mention "agents" and "waves", the coding agents and rounds of work behind
them. Branches they name were deleted. Where the code was kept, it is in a tag.

## Formats

- **`penta [a, b, c, d, e]`**: each opening is played twice with teams swapped, and pairs are counted
  by points scored: 0, 0.5, 1, 1.5 or 2.
- **`team1`**: the share of points won by team 1, whichever engine played it.
- **`.games.tsv`** (from `ablate --log`): matchup, opening number, team played by the first engine,
  its points in half-points (0-2), and game length in plies. Summarise with `python3 pairs.py <file>`.
- **`.log`** (from `bench match`): one line per finished game. "A" is the first option set.

## Recording a new result

Write down: commit, date, full command, option sets, turn order, openings file and range, time per
move or depth, threads and workers, hash size, the hardware (processor, cores, memory) and its
time on the yardstick above, and whether it was busy. Leave out personal details such as user names,
host names and home paths. Give the
result with its 95% range and the `penta` counts. Then write or update the experiment page.
