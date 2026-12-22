# Q-06 and Q-07: Exchange evaluation and table in quiescence

**Status:** tried and off, 2026-12-22

## Idea

Skip captures that lose material after a full exchange (Q-06), and use the transposition table in quiescence (Q-07). Standard techniques; no specific source was recorded.

## What we did

Options `see` and `qtt`, in 2b9df68. The table is used only past the first quiescence ply, with no reply pending.

## Conditions

positions10 at 1 thread, 16 MB, and the drop tactics. No match.

## Result

| Options | Nodes to depth 7 | Time |
|---|---|---|
| default | 4.33M | 2.75 s |
| `see` | 3.97M | 2.62 s |
| `qtt` | 4.27M | 2.76 s |
| both | 3.93M | 2.67 s |

The hardest mate stays at depth 9 with either. Raw data: [qsearch-lean.txt](../../results/qsearch-lean.txt).

## Confidence

High that each saves under 10% of the time.

## Still comparable?

Yes for nodes. Times predate V-04, which made quiescence cheaper.

## When to retry

`see` is worth another look together with S-10 or Q-08.
