# S-01: Transposition table, killers, history, PVS

**Status:** adopted, 2026-12-21

## Idea

Standard techniques for alpha-beta search. No specific source was recorded.

## What we did

Added a hash of the full two-board state (ec5e054), a lockless shared table, killers, history and
principal variation search (5c26f68), then better root ordering and a wait for the first root move
(e7130c5). Bounds are stored from team 1's point of view, so they hold at both kinds of node.

## Conditions

Fixed-depth tests only. No match or node comparison was recorded.

## Result

Fixed-depth scores are the same with and without these features (`tests/search.rs`).

## Confidence

High that they are correct. The gain in strength is not measured.

## Still comparable?

Not applicable: no numbers.

## When to retry

No need.
