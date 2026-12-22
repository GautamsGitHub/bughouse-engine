# V-03: Direct capture and check generators

**Status:** adopted, 2026-12-22

## Idea

Quiescence generated every legal move, drops included, and kept only captures. Generate just what is needed. Our own profiling.

## What we did

Added `capture_moves` and `board_moves` to the vendored shakmaty, and generate drops only on squares that
give check (b7d67f7). Sort short move lists without allocating memory (2b9df68).

## Conditions

positions10 at 1 thread, 16 MB.

## Result

Depth 6: 1.21 → 0.95 s. Depth 7: 3.34 → **2.75 s** (1.21x). Node counts are identical, and debug builds
compare the new generators with the old. Raw data: [qsearch-lean.txt](../../results/qsearch-lean.txt).

## Confidence

High.

## Still comparable?

Yes for the ratio.

## When to retry

No need.
