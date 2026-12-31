# Design

How the engine works now, and why. IDs such as S-03 refer to [IDEAS.md](IDEAS.md). Elo ranges are 95%.

## Game model (`src/game.rs`)

`Game` holds two crazyhouse boards from [shakmaty](https://github.com/niklasf/shakmaty), a turn order
and a hash.

- **Teams.** Team 1 is A-White and B-Black. Team 2 is B-White and A-Black.
- **Captures.** A captured piece goes to the partner's pocket on the other board. A captured promoted
  piece becomes a pawn again.
- **End of game.** Checkmate on either board wins for the mating team. A seat with no legal move that
  is not in check draws the game (not under `Delay`, below). There is no repetition or fifty-move rule.
- **Hash.** A Zobrist hash covers both boards, both pockets and whose turn it is. `push` updates it
  incrementally, and a test compares it with a hash computed from scratch.

### Turn order

Real bughouse has no turn order between boards, so the engine fixes one. `SeatOrder` offers three:

| Name | Order | Team 1's share of points in self-play |
|---|---|---|
| `sym` (default) | A-White, B-White, A-Black, B-Black | 48% ± 13 |
| `skew` | A-White, B-White, B-Black, A-Black | 18% ± 10 |
| `mix` | A-White, A-Black, B-White, B-Black | 57% ± 13 |

Under `sym` every seat is answered two plies later. Under `skew`, team 2 sees two moves on the other
board before it answers, which is a large advantage ([M-01](experiments/M-01-seat-order.md)).

The price of `sym` is that a team often moves twice in a row. Alpha-beta cannot cut off between those
two plies, so each depth costs about three times the nodes. This shapes much of the search work.

### Delay timing

`Timing` is either `Ordered` (one of the orders above) or `Delay`: a fixed time per move, nothing banked
([M-02](experiments/M-02-delay-timing.md)). Pausing between a team's two moves only gives the opponent an
option, so a turn is one move on each board.

- **Order within a turn.** It matters only if the first move captures a role the partner lacks and the
  partner drops it. The search follows `sym`, plus *swaps*: board A captures first, then board B drops
  that piece. Phases 4 and 5 are the positions after a swap.
- **End of game.** The first team to capture a king wins, and the game ends as soon as that is certain. A
  player with no legal move, in check or not, loses unless the partner captures a useful piece in the same
  turn. A mate that no drop could block wins at once, unless the mover's partner has no legal move: that
  king falls first.
- **Real play** uses `Game::play_on`, which accepts a move on either board. When each team is on move on
  one board, the UI's controller searches both "move now" and "wait" (`with_team_on_turn`).
- **Assumption:** players pass and drop a piece almost instantly, so a rescue needs a turn but no time. The
  search does not consider stalling to run down the clock.

The browser UI offers the same model without clocks (`session::Format::Alternating`). There the turns are
enforced, and `Game::model_result` ends the game.

`src/clock.rs` holds the clocks and timing decisions as pure functions.

## Search (`src/search.rs`)

**Team minimax.** Team 1 maximises and team 2 minimises. It is not negamax, because consecutive plies
can belong to the same team. All scores are from team 1's point of view.

**Core** ([S-01](experiments/S-01-search-core.md)): iterative deepening, principal variation search, a
lockless transposition table shared by all threads, two killer moves per ply, and a history table per
seat. Moves are ordered: table move, captures (most valuable victim first), killers, then quiet moves
and drops by history. The first move already gives 97.7% of cutoffs
([O-02](experiments/O-02-move-ordering.md)).

**Selectivity** ([S-03](experiments/S-03-graded-lmr-lmp.md)):
- *Graded late-move reductions.* A quiet move that gives no check is searched
  `0.75 + ln(depth) * ln(index) / 2.25` plies shallower, from depth 3 and the fifth move on. Killers
  and moves with good history lose one ply less.
- *Late-move pruning.* Not in check, quiet moves that give no check are skipped from index 10 at
  depth 1 and from index 22 at depth 2. Drops count as quiet moves.

**Not used:**
- *Null-move pruning.* Passing is not free here: the other board keeps moving and pockets fill up.
- *Futility and reverse futility.* Margins safe for drop tactics save too little
  ([S-05](experiments/S-05-futility-and-tuning.md)).

**Quiescence** searches captures with a stand-pat, and more
([Q-01](experiments/Q-01-stand-pat.md), [Q-04](experiments/Q-04-checks-and-evasions.md)):
- *Checks at its first ply,* drops included, unless they hang the piece. A mating drop is always
  tried.
- *Every evasion* when the side to move is in check. The other board passes until the checked seat has
  answered, and the checker then gets a follow-up capture.
- *Delta pruning,* only when the opponent moves next. When the partner moves next, it could add a
  capture of its own, and the bound would be wrong.

**Threads** split the root moves. The first is searched alone to set a bound, then the rest are shared
out. About 2.2x at 4 threads when last measured. Waiting for that first move is the main limit
([P-03](experiments/P-03-pv-help.md)).

**Time.** If the time runs out during an iteration, its result is thrown away and the previous depth's
move is played. Using the partial result is an open idea (T-01).

**Options.** Each experiment is a field of `Options`, set by name through `Options::parse`: the UCI
option `SearchOptions`, the variable `BENCH_OPTS`, or the arguments of `bench match`.
`Options::exact()` turns off everything that changes fixed-depth scores. Tests compare it with plain
minimax.

## Evaluation (`src/eval.rs`)

A hand-written score in centipawns, blended between middlegame and endgame weights:
- material, with pocket pieces at full value and pocket pawns at 90%
- mobility, centralisation, bishop pair, rooks on open files
- passed, isolated and doubled pawns, and pawn shelter for the king
- **king danger:** enemy attacks on the squares around the king (squared) and squares nobody defends
- **drop threat:** empty, undefended squares near the king when the enemy holds something to drop

King danger and mobility matter most: removing either cost about 60 Elo at depth 3
([E-01](experiments/E-01-eval-ablation.md)).

Every term has a percent weight in `Weights`, so it can be switched off or scaled for a test.

A move changes little on the other board, so `evaluate()` caches each board's score by its hash. About
85% of lookups hit, which made the search 1.35x faster with identical output
([V-04](experiments/V-04-eval-cache.md)). `tests/eval_identical.rs` pins the output.

## Speed

Captures and checking moves are generated directly instead of filtering all legal moves. Pockets are
edited in place, and a cheap probe usually proves a position is not over. These needed three small
additions to shakmaty, so it is vendored in `vendor/shakmaty`. Release builds use full link-time
optimisation, the largest single gain ([V-02](experiments/V-02-push-and-build.md),
[V-03](experiments/V-03-direct-generators.md)).

## Tools (`src/bin/`)

| Tool | Use |
|---|---|
| `bench` | speed, node counts, and matches between search option sets |
| `ablate` | matches between evaluation variants at fixed depth |
| `genopen` | generate balanced openings |
| `evalbench`, `evalstats` | evaluation speed and the size of each term |
| `match` | the evaluation against material only, at a fixed time per move |
| `play`, `replay` | write and replay games as bughouse PGN |
| `ui` | the browser UI: an HTTP server around `src/session.rs` |

`replay` assumes the old `skew` order. For games written now, set `BUGHOUSE_ORDER=sym`.

`ablate --standpat` uses a small reference search of its own rather than the engine's search.

The browser UI also builds without a server (`web/build.py`, `src/web.rs`, `web/backend.js`). The page holds
the game in one WebAssembly instance and searches in another, in a Web Worker. Threads in WebAssembly need
special HTTP headers, which many static hosts cannot send, so there is one. A search cannot be interrupted
there either: the page terminates the worker and starts a new one, which loses the hash table. So this
build does not ponder.

Data: `openings/balanced1000-sym.txt` for matches (`balanced1000.txt` is the older `skew` set),
`bench/positions10.txt` for benchmarks, and `bench/positions40.txt`, the larger set it came from.
