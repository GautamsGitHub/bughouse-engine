# S-08: Prune harder in same-team pairs

**Status:** inconclusive, off by default, 2026-12-22

## Idea

Under `sym` a team often moves twice in a row. Alpha-beta cannot cut off between those plies, so the pair
branches like one very wide ply. Prune harder at its second node. Our own idea.

## What we did

Option `pair` (f07f9c0): prune from index 4 and 14 at depths 1 and 2 instead of 10 and 22, and reduce
two plies more. It was the default from 0a817c2 until d35de27.

## Conditions

positions10 at 1 thread. Two matches, `sym`, `balanced1000-sym.txt`, one thread per side:
- first: 60 pairs, 80 ms, 5 workers
- confirmation: 50 pairs, 130 ms; the number of workers was not recorded

## Result

- Depth 7: 4.33M → 2.20M nodes, about **1.65x faster**. Drop tactics intact.
- First match: +35 [-27, +99], penta [12, 0, 30, 0, 18].
- Confirmation: **-56 [-129, +12]**.
- Pruning harder at depths 2-3 lost the hardest mate. Limiting it to quiet first moves (`pairquiet`)
  halved the saving.

Raw data: [pair-selectivity.txt](../../results/pair-selectivity.txt). The confirmation match is recorded only here
and in commit d35de27.

## Confidence

Low either way. Both ranges include zero, and the matches disagree in sign.

## Why, we think

Interpretation: the extra depth may be paid for with missed quiet moves that the tactics do not test.

## Still comparable?

Yes: same turn order, openings and engine as today.

## When to retry

With a budget of several hundred pairs at one fixed time.
