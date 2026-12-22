# E-01, E-02, E-04: What the evaluation terms are worth

**Status:** E-01 and E-02 adopted; E-04 inconclusive, 2026-12-21

## Idea

Measure each part of the hand-written evaluation by switching it off. E-02: count pocket pieces in full
instead of discounting them by waiting time. E-04: double the king danger.

## What we did

Built `ablate`, which plays variants on paired openings at fixed depth. Fixed drop threat, which
counted back-rank squares even when the enemy held only pawns. `pocket_wait` was switched off in 83b58f7.

## Conditions

- Depth 3 with ablate's own stand-pat search: 100 pairs, plus 100 fresh openings for E-02.
- Depth 2 with the engine's search of that time: 300 pairs.

Both under `skew` with `balanced1000.txt`.

## Result

| Comparison | Depth 3 | Depth 2 |
|---|---|---|
| Full evaluation vs material only | **+215 ± 49** | +195 ± 29 |
| Without king danger | -60 ± 35 | +1 ± 23 |
| Without mobility | -60 ± 42 | -39 ± 22 |
| Without drop threat | -16 ± 32 | -13 ± 18 |
| **E-02:** no waiting discount | +44 ± 36; fresh openings +35 ± 33 | +8 ± 20 |
| **E-04:** king danger at 200% | +24 ± 40 | |

Team 1 won only 16-28% of the points at depth 3, whichever engine played it. Pairing the openings cancels
this, but makes the ranges wider.

Raw data: [ablation-d3-standpat.txt](../../results/ablation-d3-standpat.txt),
[ablation-d2-engine.txt](../../results/ablation-d2-engine.txt).

## Confidence

High for the full evaluation, king danger and mobility at depth 3. Good for E-02, which held on fresh
openings.

## Why, we think

Interpretation: king danger needs the search to see the attack, which depth 2 cannot. A piece in hand can
land anywhere, so waiting for a turn costs little.

## Still comparable?

Partly. Fixed shallow depth, the old turn order, and at depth 3 not the engine's own search.

## When to retry

Repeating the ablation under `sym` with the engine's search would show whether the terms still matter at today's depths.
