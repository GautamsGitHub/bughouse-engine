# Q-04: Checks and evasions in quiescence

**Status:** adopted, 2026-12-21

## Idea

Most bughouse mates come from checking drops, which a capture-only quiescence cannot see. Suggested in the
[strategy report](../research/bughouse-strategy.md), section 3, from Stockfish practice and a TalkChess
thread on drops.

## What we did

Options `qchecks` and `qevasion`, on by default in 2b2dc9a.
- At the first quiescence ply, also search non-capturing checks, unless they hang the piece.
- When in check, search every evasion.
- The other board passes until the checked seat has answered. The checker then gets a follow-up capture.

The report suggested only knight, queen and rook drops. We allow every piece.

## Conditions

- First match: 60 pairs, 100 ms, 5 workers, `skew`, `balanced1000.txt`.
- Re-check on 2026-12-22: 60 pairs, 80 ms, `sym`, `balanced1000-sym.txt`, against
  `noqchecks,noqevasion`, after S-03 and V-04.

## Result

| | Drop tactics solved | First match |
|---|---|---|
| neither | 0 of 7 | |
| `qevasion` only | 0 of 7 | |
| `qchecks` only | 6 of 7 | +41 [-18, +101] |
| both | **7 of 7** | +41 [-8, +91] |

- Re-check under `sym`: **+64 [+9, +123]**, penta [7, 0, 35, 0, 18].
- Cost of both: about 1.6x the nodes at depth 5 when added, and about 1.12x the time to depth 7 at the
  re-check.

Raw data: [qchecks.txt](../../results/qchecks.txt). The re-check is recorded only here.

## Confidence

High. The tactics are clear and the re-check excludes zero.

## Why, we think

Interpretation: these are the tactics that decide games, and they start just past the search horizon.

## Still comparable?

The re-check: yes. The first match: partly (`skew`).

## When to retry

No need.
