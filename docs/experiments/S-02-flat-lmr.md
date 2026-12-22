# S-02: Flat late-move reductions

**Status:** adopted 2026-12-21, replaced by [S-03](S-03-graded-lmr-lmp.md) the same day

## Idea

Search late quiet moves one ply shallower first. Standard technique; no specific source was recorded.

## What we did

One ply less from the fifth move on, except for moves that give check. Added in 7b944c9, on by default in 1610ac4.

## Conditions

1 s per move, 50 pairs, `balanced1000.txt`, `skew`.

## Result

Depth-5 nodes on positions10 fell from 1.14M to 0.39M. Match: +42 [-24, +111]. The numbers are in the commit message; there is no results file.

## Confidence

The node saving is certain. The match includes zero, so it is probably stronger.

## Still comparable?

Partly. It was measured under the old `skew` turn order, on a much earlier engine.

## When to retry

No: S-03 does more.
