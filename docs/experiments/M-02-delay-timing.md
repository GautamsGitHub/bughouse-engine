# M-02: Delay timing

**Status:** available as `Timing::Delay`, off by default, 2026-12-24

## Idea

In real bughouse nobody has to move in a fixed order. Take a simple clock: 10 seconds for each move, reset
on every turn, nothing banked. A team on move on both boards gains nothing by pausing between its two
moves, so teams alternate turns, and a turn is one move on each board in either order.

The order matters only when the first move captures a piece the partner does not hold and the partner
drops it. A player who is checkmated may also wait for a blocking piece until the time runs out.

## What we did

- **Order.** The search follows `sym`, with board B first in each turn. It adds *swaps*: board A's
  capture first, after which B may only drop the captured piece. All other pairs are already covered.
- **Mates.** A mate that a drop could block ends the game only if the partner cannot supply the piece
  within the turn. Mates next to the king, by a knight or pawn, or by double check end it at once.
- **Quiescence.** When a player has no move, it searches every partner capture that could help.
- **Interfaces.** `Game::play_on` plays real moves on either board. The UCI option `SeatOrder` became
  `Timing`, and under `delay` moves name their board (`A:e2e4`).

Code: a993bb0 and d4a3884.

## Conditions

`bench/positions10.txt`, default options. Depth: 10 s per position, 4 threads, 64 MB table, one run. Node
counts: depth 7, 1 thread, 16 MB.

## Result

| | `sym` | `delay` |
|---|---|---|
| Average depth in 10 s (9 positions without a forced mate) | 10.9 | 10.9 |
| Nodes to depth 7, all 10 positions | 4.33M | 5.09M (+17%) |

Depth was the same in 7 of the 9 positions, one deeper in one and one shallower in one. In one position
the best move is a swap, and it scores about 1100 centipawns better than `sym`'s choice.

`sym` itself has the same node counts as before and is within about 1% of its old speed.

Raw data: [delay-depth.txt](../../results/delay-depth.txt).

## Confidence

High that the search follows the model: `tests/delay.rs` compares it with a brute force that tries both
orders everywhere, 2 to 4 plies deep. Fair on depth: ten positions, one run, and threads make the
result vary.

**Not tested:** playing strength, whether the format favours one team, drop tactics under `delay`, and how
often swaps or waiting mates decide a game.

## Known gap in the model

The model lets a mated player wait for the partner even if the mating team has not yet played its other
move. With real clocks that team can mate first and then sit on the other board. Example: B-Black mates one
second into the turn. A-White then waits until its own time is nearly up, at 10 seconds. B-White's time
ends at 11 seconds, so A-Black has about one second to capture a piece and B-White to drop it. The search
is therefore too hopeful for the side being mated, and does not know that mating first and waiting is
strong.

## When to retry

Tune the pruning for `delay`, or fix the gap above, once there are real games in this format.
