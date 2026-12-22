# E-05, E-06, E-07: Per-board taper, mobility, pocket pieces in king danger

**Status:** E-05 and E-06 tried and off; E-07 inconclusive, 2026-12-21

## Idea

- E-05: blend middlegame and endgame weights separately per board. The shared version hardly ever uses the
  endgame weights.
- E-06: weigh mobility more.
- E-07: add the pieces the enemy holds to the king danger. Multi-variant Stockfish has a term with this
  aim.

## What we did

Weights `phase_board`, `mobility` and `drop_danger`, in f69e652.

## Conditions

Depth 3 with ablate's stand-pat search, 150 pairs each, `skew`, `balanced1000.txt`. E-07 also on 150 fresh openings.

## Result

| Variant | Elo |
|---|---|
| E-05 per-board taper | -14 ± 26 |
| E-06 mobility 150% | +7 ± 33 |
| E-06 mobility 200% | -5 ± 29 |
| **E-07 `drop_danger` 100%** | **+22 ± 28; fresh +20 ± 30; pooled +21 ± 20** |
| E-07 replacing drop threat | -10 ± 31 |
| E-07 at 200% | -36 ± 35 |

Raw data: [eval-tuning-d3.txt](../../results/eval-tuning-d3.txt).

## Confidence

Moderate that E-07 helps a little: both samples agree, and the pooled range just excludes zero. It stayed
off because the effect is small and only clear wins change a default.

## Why, we think

Interpretation for E-05: bughouse rarely reaches an endgame.

## Still comparable?

Partly: old turn order, fixed depth, not the engine's own search.

## When to retry

E-07 is the best evaluation candidate. Test it with the engine's search under `sym`.
