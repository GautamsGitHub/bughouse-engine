# S-03: Graded late-move reductions and late-move pruning

**Status:** adopted, 2026-12-21

## Idea

Reduce later moves more at greater depth, and near the leaves skip very late quiet moves. Bughouse
positions often have over 100 legal moves, most of them drops. Under `sym`, alpha-beta also cannot cut
off between two plies by the same team. Standard techniques; no specific source
was recorded.

## What we did

Options `lmrgrade` and `lmp` (ac4683a), on by default in e742604.
- Reduction: `0.75 + ln(depth) * ln(index) / 2.25`, one ply less for killers and for good history.
- Pruning: from index 10 at depth 1 and index 22 at depth 2, drops included.
- Never applied to the table move, captures, promotions or checks. Pruning is off when in check.

## Conditions

positions10 at 1 thread, 16 MB. Match: 60 pairs, 60 ms per move, 2 workers, `sym`, `balanced1000.txt`.

## Result

| Options | Nodes to depth 7 | Time |
|---|---|---|
| neither | 28.2M | 13.27 s |
| `lmp` | 8.5M | 5.98 s |
| both | 4.33M | 3.67 s |

Re-measured after the merge on a quiet machine: depth 6 4.21 → 1.22 s, depth 7 14.04 → 3.36 s.

Match against neither: **+147 [+85, +220]**, penta [5, 0, 25, 2, 28]. Shallow and deep drop tactics are
solved at the same depth. Raw data: [depth-selectivity.txt](../../results/depth-selectivity.txt), baseline in
[depth-baseline.txt](../../results/depth-baseline.txt).

## Confidence

High. This is the largest measured gain from a search change.

## Why, we think

Interpretation: the ordering is already good, so late quiet moves rarely matter, and drops make the lists very long.

## Still comparable?

Mostly. Same turn order, but the match used the older openings and a slower engine.

## When to retry

S-10 (using history to prune sooner) is the natural next step.
