# E-08, E-09, E-10: Pocket premium, safe drop checks, boxed-in king

**Status:** inconclusive, off, 2026-12-21

## Idea

From the [strategy report](../research/bughouse-strategy.md):
- E-08: a piece in hand is worth more than on the board. An old server guide says "a knight in the hand is
  worth two on the board".
- E-09: count squares where the enemy could safely drop a checking piece, as Multi-variant Stockfish and
  Fairy-Stockfish do.
- E-10: add more danger when the king also has no flight square, as Fairy-Stockfish does.

## What we did

Weights `pocket_bonus`, `safe_checks` and `boxed_king`, in 11b2012. Our weights are our own, and unlike
Fairy-Stockfish we count only pieces the enemy already holds.

## Conditions

Depth 3 with ablate's stand-pat search, 60 pairs each, `skew`, `balanced1000.txt`.

## Result

| Variant | Elo |
|---|---|
| E-08 at 112%, pocket pawns in full | -23 ± 42 |
| E-09 | +53 ± 46; **fresh openings -29 ± 55**; pooled +12 ± 36 |
| E-09 and E-10 | +41 ± 40 |

Raw data: [eval-quickwins.txt](../../results/eval-quickwins.txt).

## Confidence

Low. E-09 looked like a win until it was repeated on fresh openings.

## Why, we think

Interpretation: quiescence now searches these checks (Q-04), which may leave less for the evaluation to add.

## Still comparable?

Partly: old turn order, fixed depth, not the engine's own search.

## When to retry

E-09 together with E-07 under `sym`, with 150 pairs or more.
