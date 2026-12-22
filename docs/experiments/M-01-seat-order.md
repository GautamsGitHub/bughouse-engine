# M-01: Turn order

**Status:** adopted, 2026-12-21

## Idea

Team 1 won only 15-20% of points in self-play. Our guess was that the fixed turn order caused it: under
the old order, `skew`, team 2 saw two moves on the other board before it had to answer.

## What we did

Made the order configurable (`SeatOrder`, 4d4dc3e) and compared three. `sym` became the default in
2a4fd43. While testing we found and fixed a bug: delta pruning assumed the opponent moves next, which
is false when a team moves twice in a row.

## Conditions

Default engine against itself, 100 ms per move, 1 thread per side, 60 games per order. Openings:
`balanced1000.txt` without the 239 lines that `mix` cannot reach.

## Result

| Order | Team 1's share of points |
|---|---|
| `skew` | 0.183 ± 0.098 |
| `sym` | 0.483 ± 0.126 |
| `mix` | 0.567 ± 0.125 |

`sym` needs about 3x the nodes and 2.1x the time to reach depth 6. Raw data:
[seatorder.txt](../../results/seatorder.txt).

## Confidence

High that `skew` was unfair. The data cannot separate `sym` from `mix`; we chose `sym` because every seat
waits equally long for its answer.

## Why, we think

Interpretation: seeing two moves on the other board before answering is a free "sit". The extra nodes come
from same-team pairs, where alpha-beta cannot cut off.

## Still comparable?

Yes for the shares. Speeds are out of date.

## When to retry

No need, unless the engine gets a model of real clocks.
