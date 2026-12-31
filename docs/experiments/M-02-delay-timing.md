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
- **Without clocks.** Since 2026-12-31 the browser UI also has the turn structure without clocks: teams
  alternate, and choose which board to move on first.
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

## Assumption in the model

Players can capture, pass and drop a piece almost instantly, and nobody stalls to run down the clock. A team
could mate first and then wait on the other board until its own time is nearly up, leaving about a second
for a rescue. Between engines that is enough time, so the search treats it as a normal turn.

## Change on 2026-12-31: how games end

The rules now follow from one principle: the first team to capture a king wins.

- **No legal move and not in check** is a loss if no piece comes in time. It was a draw.
- **Mating while your partner has no legal move** loses, unless the mating move captures a piece that frees
  the partner. The opponents move next and capture that king first. It was a win.

Nodes to depth 7 went from 5,088,469 to 5,088,460, and `sym` did not change. Raw data:
[delay-mates.txt](../../results/delay-mates.txt).

## When to retry

Tune the pruning for `delay` once there are real games in this format.
