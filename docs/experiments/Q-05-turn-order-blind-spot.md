# Q-05 and S-09: Closing the turn-order blind spot

**Status:** Q-05 inconclusive; S-09 tried and off, 2026-12-21

## Idea

Under the old `skew` order, one of the last two moves searched was always team 1's, and its reply fell
beyond the horizon. We thought this caused team 1's poor results. Our own idea.

## What we did

- `parity` (S-09, 40f2ce4): only report iterations that end on a team 2 move.
- `qreply` (Q-05, e16c64b): make every last move get its same-board reply before anyone may stand
  pat.

## Conditions

100 ms per move, 5 workers, 60 pairs, `balanced1000.txt`, `skew`.

## Result

| Option | Elo | Team 1's share |
|---|---|---|
| `parity` | **-58 [-104, -15]** | 18% |
| `qreply`, first version | -3 [-43, +37] | 12% |
| `qreply`, final | -23 [-69, +22] | 15% |

`qreply` avoids the test blunder but costs 1.5-2x the nodes at depths 4-5. Raw data:
[turnorder.txt](../../results/turnorder.txt).

## Confidence

High that neither fixes the team bias. `qreply` itself is probably no gain.

## Why, we think

The bias came from the order itself, as [M-01](M-01-seat-order.md) then showed.

## Still comparable?

No. The blind spot has a different shape under `sym`, and `parity` does nothing there.

## When to retry

Low priority.
