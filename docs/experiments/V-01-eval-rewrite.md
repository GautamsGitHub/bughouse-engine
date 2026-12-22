# V-01: Shared attack maps in the evaluation

**Status:** adopted, 2026-12-21

## Idea

King danger looked up the attackers of every square around the king. Compute each side's attacks once and share them. Our own analysis.

## What we did

Shared attack maps, compile-time mask tables, and a copy compiled with the POPCNT instruction (6653855).

## Conditions

`bench prof` on positions10; `evalbench` on 20,000 random positions. The numbers are in the commit message; there is no results file.

## Result

1480 → **473 ns** per call on positions10, and 1830 → 600 ns on random positions. No differences in 80,000 comparisons with the old code (`tests/eval_identical.rs`).

## Confidence

High.

## Still comparable?

No: later build and cache changes altered the timings.

## When to retry

No need.
