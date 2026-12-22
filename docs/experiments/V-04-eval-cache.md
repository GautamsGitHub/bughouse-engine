# V-04: Per-board evaluation cache

**Status:** adopted, 2026-12-22

## Idea

A move leaves the other board unchanged, apart from its pockets after a capture. Cache each board's score by its hash. Our own idea.

## What we did

8192 entries (256 KB) per thread inside `evaluate()` (a4ca32e).

## Conditions

positions10 at 1 thread, old and new builds alternated, best of 3.

## Result

Depth 6: 0.949 → 0.704 s. Depth 7: 2.777 → **2.071 s** (1.34x). About 85% of lookups hit, and a call takes
255 ns instead of 617 in `evalbench`. Moves, scores and
node counts are identical. Raw data: [eval-speed.txt](../../results/eval-speed.txt).

## Confidence

High.

## Why, we think

Hits exceed 50% because sibling moves and repeated searches also meet the same boards again.

## Still comparable?

Yes.

## When to retry

It gets in the way of any term that depends on both boards at once, or on whose turn is next. Such a term
must be added outside the cached part.
