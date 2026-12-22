# P-03: Helpers on the first root move

**Status:** tried and off, not merged, 2026-12-21. Code in tag `exp/P-03-pv-help`

## Idea

With root splitting, the other threads wait while one thread searches the first root move. Give them
something useful to do. Our own analysis.

## What we did

First we measured where threads wait. Then we tried three things (0e54290):
- *speculation:* search other root moves with a guessed bound
- *join:* help another thread with its root move
- *`pvhelp`:* search ahead along the expected line of the first move and leave the results in the table

Only `pvhelp` was kept, in the tag.

## Conditions

positions10, 16 MB, `sym`, before S-03. Another job was running, so times are ±10%. No match.

## Result

At 4 threads and depth 7, threads were busy 69% of the time. They spent 22% waiting for the first move and 8%
at the end of each depth. Removing all of that would give at most about 1.4x.

| | Before | `pvhelp` |
|---|---|---|
| 4 threads, depth 6 | 1.61 / 1.71 s | 1.50 / 1.49 s |
| 4 threads, depth 7 | 5.45 / 5.21 s | 4.98 / 5.20 s |
| 2 threads, depth 7 | 7.99 / 7.69 s | 8.51 / 7.91 s |

Of the speculative searches, only 54 of 186 were usable. Joining was faster at depth 7 but slower at depth
6. Raw data: [thread-scaling.txt](../../results/thread-scaling.txt).

## Confidence

Good that the gain is small.

## Still comparable?

Partly. S-03 made the tree leaner, and root splitting scales worse with it. Speedup at 4 threads:

| | Before S-03 | After S-03 |
|---|---|---|
| depth 6 | 2.75x | 2.27x (1.21 → 0.54 s) |
| depth 7 | 2.50x | 2.16x (3.34 → 1.55 s) |

## When to retry

Not in this form. Splitting inside the tree (P-04) is the way past the limit.
