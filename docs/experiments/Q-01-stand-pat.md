# Q-01, Q-02, Q-03: Stand-pat quiescence and its variants

**Status:** Q-01 adopted; Q-02 inconclusive; Q-03 tried and off

## Idea

The first quiescence had to capture whenever it could, even at a loss. Let a side stop at the static
score instead (Q-01). Variants: pass while the other board still owes a recapture (Q-02), and skip
captures that obviously lose material (Q-03). Q-01 is standard; Q-02 is our own idea for two boards.

## What we did

Options `qsp`, `qpass`, `qlite` and delta pruning (489d1cb), and `qsee` (5c11169). `qsp` became the
default in 668a444.

## Conditions

Q-01: 45 games at 1 s per move, `skew`. Q-03: re-measured on 2026-12-22 with
[Q-06](Q-06-see-and-table.md).

## Result

- **Q-01:** won **37-8** against forced captures. No range was recorded. `tests/qsearch_standpat.rs`
  covers the blunder it fixes.
- **Q-02:** no measurement was recorded.
- **Q-03:** 3.93M instead of 4.33M nodes at depth 7, but the hardest mate is found at depth 12 instead of
  9 ([qsearch-lean.txt](../../results/qsearch-lean.txt)).

## Confidence

High for Q-01, given the margin. None for Q-02.

## Why, we think

Interpretation: forced captures made leaf scores close to random in positions with only bad captures.

## Still comparable?

Q-01: Partly. It was measured under the old `skew` turn order, on a much earlier engine.

## When to retry

Q-02 could be measured under `sym`, where the other board always moves in between.
