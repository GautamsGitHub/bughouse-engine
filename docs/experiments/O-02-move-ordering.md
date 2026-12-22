# O-02 and O-03: Countermoves and exchange-based capture ordering

**Status:** tried and off, 2026-12-22. Code in tag `exp/O-02-move-ordering`

## Idea

Try the likely refutation earlier: the quiet move that last answered this move (O-02), and losing captures
later (O-03). Standard techniques; no specific source was recorded.

## What we did

Options `cm`, `cmboard`, `seeorder`, `seelast` and `seeequal`, plus counters that show where cutoffs
happen (3d97b84). None of it is on `main`.

## Conditions

positions10 and positions40 at 1 thread, 16 MB. No match, because nothing came near a 1.25x saving.

## Result

**97.7% of cutoffs already come from the first move.** Perfect ordering would save at most about 19% of
nodes at depth 7. (The results file's summary says about 15%; its detailed count gives 19%.)

| Options | Nodes to depth 7 |
|---|---|
| default | 4.33M |
| `cm` | +4.8% |
| `cmboard` | +6.9% |
| `seeorder` | +0.5% (-5.4% on positions40, depth 6) |
| `seelast` | +27% |

Most nodes are depth-1 nodes that never cut off, plus the quiescence below them. Raw data:
[move-ordering.txt](../../results/move-ordering.txt).

## Confidence

High.

## Why, we think

Interpretation: killers already hold most refutations.

## Still comparable?

Yes.

## When to retry

Not for ordering in general. O-04 (nodes that refute root moves) is a smaller, separate target.
