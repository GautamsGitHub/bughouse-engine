# S-05, S-06, S-07: Futility, reverse futility, tighter pruning

**Status:** tried and off, 2026-12-22

## Idea

Near the leaves, skip moves that cannot lift a hopeless static score (futility), or stop when the score is
already far beyond the bound (reverse futility). Also try stronger settings for S-03. Standard techniques;
no specific source was recorded.

## What we did

Options `futility` (`fut1`, `fut2`), `rfp` (`rfpdepth`, `rfpmargin`), `lmp1` to `lmp3` and `lmrdiv`, in
8f8a798.

## Conditions

positions10 at 1 thread and the drop tactics. One match: 80 ms, 4 workers, `sym`, `balanced1000.txt`,
stopped after 77 games.

## Result

| Options | Nodes to depth 7 (default 4.33M) | Drop tactics |
|---|---|---|
| `lmp1=8,lmp2=16` | 4.16M | hardest mate later |
| `lmrdiv=175` | 3.84M | hardest mate later |
| `futility` 250/500 | 3.38M | hardest mate at depth 11, not 9 |
| `futility` 400/800 | 3.49M | intact |
| `rfp` | 3.54M | misses a rook-drop attack under `skew` |

- With the evaluation cache (V-04), `futility` 400/800 was only about 5% faster.
- `futility` 400/800 with `rfp` at depth 1 was behind 35-42 when the match was stopped. It has no range.

Raw data: [prune-round2.txt](../../results/prune-round2.txt).

## Confidence

High that these settings lose tactics or save little. Their playing strength was not properly measured.

## Why, we think

Interpretation: a quiet drop can change everything in bughouse, so the static score is a poor guide to
what a quiet move can do.

## Still comparable?

Yes for nodes. Times are out of date.

## When to retry

If the evaluation becomes much better at spotting drop threats.
