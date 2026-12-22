# P-02: Lazy SMP

**Status:** inconclusive, probably worse; not merged, 2026-12-22. Code in tag `exp/P-02-lazy-smp`

## Idea

Every thread searches the whole tree on its own and shares only the transposition table. Stockfish has done
this since version 7. See the [parallel-search report](../research/parallel-search.md).

## What we did

Option `lazysmp` (a848d2e). Helpers with odd numbers search one ply deeper, following Martin Sedlak's
scheme for Cheng, and thread 0 decides the move. Unlike Stockfish, there is no voting between threads.

## Conditions

100 ms per move, 4 threads per engine, 64 MB, 60 pairs, 2 workers, `sym`, `balanced1000.txt`, against root splitting.

## Result

- Match: **-47 [-106, +10]**, penta [17, 0, 34, 0, 9].
- To a fixed depth: 1.1-1.3x slower, with about 1.5x the nodes at depth 7. This was expected.

Raw data: [lazy-smp.txt](../../results/lazy-smp.txt).

## Confidence

Moderate. Probably worse, not proven.

## Why, we think

Interpretation: published gains are measured against one thread, while ours had to beat a root split that
already gives more than 2x at 4 threads.

## Still comparable?

Partly: the engine has become faster since, which helps both sides.

## When to retry

As P-02b, with voting or more varied helpers, or on a machine with many more cores.
