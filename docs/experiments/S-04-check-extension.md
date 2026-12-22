# S-04 and O-01: Check extension, and quiet checks ordered early

**Status:** tried and off, 2026-12-21

## Idea

Mates in bughouse are often chains of checking drops. Search checks deeper (S-04), or earlier (O-01).
Suggested in the [strategy report](../research/bughouse-strategy.md), section 3.

## What we did

Options in ac4683a:
- `checkext` extends a check far enough that the checked seat's reply is in the main search, at most 4
  plies per line. An ordinary one-ply extension would stop short under this turn order.
- `checkorder` sorts quiet checks just after the killers.

## Conditions

positions10 at 1 thread and `tests/deep_tactics.rs`, both on top of S-03. No match.

## Result

| Options | Nodes to depth 7 | Hardest mate found at |
|---|---|---|
| S-03 only | 4.33M | depth 9 |
| `checkorder` | 4.12M (same time) | depth 10 |
| `checkext` | 10.89M | depth 11 |

Raw data: [depth-selectivity.txt](../../results/depth-selectivity.txt).

## Confidence

High that `checkext` is too expensive in this form.

## Why, we think

Interpretation: quiescence already searches checks and evasions (Q-04), so the extension mostly repeats that work.

## Still comparable?

Yes for nodes. Times are out of date.

## When to retry

Perhaps an extension limited to checks with few legal evasions.
