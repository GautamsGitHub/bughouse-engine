# V-02: Cheaper moves and link-time optimisation

**Status:** adopted, 2026-12-21

## Idea

Playing a move rebuilt whole positions for each capture and generated every legal move just to see whether the game was over. Our own profiling.

## What we did

Edit pockets in place (2c0a754), probe cheaply for a legal move (500d926), update hashes
incrementally (a8ea571), and use fat link-time optimisation (b7599c3).

## Conditions

positions10, depth 6, 1 thread, `skew`. Machine shared, so ±10%.

## Result

| After | Million nodes per second |
|---|---|
| start | 1.01-1.02 |
| `target-cpu=native` | 1.02-1.03 |
| pockets in place | 1.09-1.11 |
| legal-move probe | 1.16-1.17 |
| incremental hash | 1.22-1.23 |
| fat LTO | **1.47-1.49** |

Search output is identical at every step. Thin LTO gave about 1.25. The cost is build time: `cargo test --release` takes about 2
minutes instead of 11 seconds. Raw data: [speed.txt](../../results/speed.txt).

## Confidence

High.

## Why, we think

Interpretation: LTO lets shakmaty's small functions be inlined.

## Still comparable?

No for the absolute speeds. The ranking of the steps should hold.

## When to retry

`target-cpu=native` gains almost nothing alone and makes binaries non-portable. Dropping it is an open
decision.
