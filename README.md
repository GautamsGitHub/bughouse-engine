# bughouse-engine

_Contains vibe coding_

A bughouse chess engine in Rust, with a UCI interface and a small browser UI for playing against it.

**[Play it in your browser](https://gautamsgithub.github.io/bughouse-engine/)**, with nothing to install.

Bughouse is played by two teams of two on two boards. A piece you capture goes to your partner, who
may drop it on their own board instead of making a move.

## The model

The engine searches both boards as **one game with a fixed turn order**. By default the order is
A-White, B-White, A-Black, B-Black, repeating. Team 1 is A-White and B-Black; team 2 is B-White and
A-Black. One engine plays both seats of a team.

This leaves out the real-time side of bughouse, which the second mode below partly restores:
- **Clocks:** there are none, so there is no time pressure and no flagging.
- **Sitting:** a player cannot wait for a piece. A checkmate ends the game even if the partner could
  have supplied a blocking piece a moment later.
- **Partner talk:** not needed, because one search decides for both seats.

**Delay mode** models a simple clock: a fixed time per move (say 10 seconds) that resets every turn, with
nothing banked. Teams then alternate turns, and a turn is one move on each board in either order. The first
team to capture a king wins, so a player with no legal move loses unless the partner captures a useful piece
in time. Choose it in the browser UI, with or without clocks, or with the UCI option `Timing`. See
[M-02](docs/experiments/M-02-delay-timing.md).

Treat it as an analysis engine for these simplified games, not as a bot for live bughouse servers.

## Build and run

You need Rust 1.97 or newer.

```
git clone https://github.com/GautamsGitHub/bughouse-engine
cd bughouse-engine
cargo build --release
cargo test --release
```

The first test build takes a couple of minutes because of link-time optimisation. Builds target your
own CPU (`target-cpu=native` in `.cargo/config.toml`), so binaries may not run on another machine.

### Browser UI

```
cargo run --release --bin ui
```

Open http://localhost:8080. You play one whole team, in one of three formats:
- **No clock, fixed order:** the four players move in turn. The engine thinks until you press "Move now", or
  for a time you choose.
- **No clock, teams take turns:** A-White starts. Then each team moves once on each board, starting on
  whichever board it likes. A player with no legal move has lost as soon as the partner cannot help in the
  same turn.
- **Timed** (delay mode): choose the seconds per move (default 10) and press "Start the clocks". You may move on either
  board whenever it is your turn there. If your time runs out, you lose.

To choose the port, threads and hash size in MB:
`cargo run --release --bin ui -- 8080 4 64`.

### Browser UI without a server

```
rustup target add wasm32-wasip1
web/build.py
```

This writes `target/web/index.html`: the same page with the engine inside as WebAssembly, in one file of
about 300 KB. Open it directly or put it on any static host. Publishing a GitHub release builds it,
attaches it to the release and deploys it to the page linked at the top. It needs Python 3 to build. The engine uses
one thread and does not think on your time, so it is weaker than the local server.

### UCI

```
cargo run --release --bin bughouse-uci
```

```
uci
position startpos moves e2e4 e2e4 e7e5
go depth 64 movetime 2000
```

- Moves are listed in turn order across both boards. Drops look like `N@f3`.
- Positions are two crazyhouse FENs: `position fen <fenA> | <fenB> [moves ...]`.
- Scores are from the point of view of the team to move.
- With `Timing` set to `delay`, moves name their board: `A:e2e4`, `B:N@f3`.
- Options: `Threads`, `Hash` (MB), `Timing` (`sym`, `skew`, `mix`, `delay`) and `SearchOptions`, a
  comma-separated list for experiments.
- **`go` stops at depth 3 unless you give a depth**, even with `movetime`. Use `go depth 64 movetime N`
  or `go infinite`.

Ordinary chess GUIs cannot show two boards, so expect to use the browser UI or your own tool.

## Strength

There is no rating. The engine has never been matched against another bughouse engine or measured
against people. We only know how versions compare with each other. Differences are in Elo with 95%
error ranges, each from a small match (60 to 100 pairs of games):

| Comparison | Result | Conditions |
|---|---|---|
| Full evaluation vs counting material | +215 ± 49 | depth 3, test search, older turn order |
| Pruning late quiet moves vs not | +147 [+85, +220] | 60 ms per move |
| Checks in quiescence vs not | +64 [+9, +123] | 80 ms per move |

These numbers come from different versions and conditions, so they do not add up to a total.
On an AMD Ryzen 5 5625U (6 cores, 12 threads), one thread searches about 2 million positions per second
and reaches depth 7 in about 0.2 s per position on average over the ten benchmark positions. To compare your
machine, run `target/release/bench detail bench/positions10.txt 7 1`. Four threads were about 2.2 times as fast as one when last measured.

## Limitations

- The fixed turn order, or the simple clock of delay mode. Banked time is not supported.
- Delay mode has not been tested for strength.
- `go` ignores clock times (`wtime`, `btime`).
- There are no draws by repetition or by the fifty-move rule. The match tools cap game length instead.
- The evaluation is hand-written. There is no neural network and no opening book.

## Finding your way around

| Path | What is there |
|---|---|
| [docs/DESIGN.md](docs/DESIGN.md) | how the engine works and why |
| [docs/IDEAS.md](docs/IDEAS.md) | every idea, tried or not, with its status |
| [docs/experiments/](docs/experiments/) | one page per experiment |
| [docs/research/](docs/research/) | reports on bughouse strategy and parallel search |
| [docs/SOURCES.md](docs/SOURCES.md) | sources and what they were used for |
| [results/](results/README.md) | raw results |
| [CLAUDE.md](CLAUDE.md) | how to work on the engine, for coding agents and people |

## Credits

- Chess and crazyhouse rules: [shakmaty](https://github.com/niklasf/shakmaty) by Niklas Fiekas, with
  small local changes listed in [vendor/shakmaty/CHANGES.md](vendor/shakmaty/CHANGES.md).
- Piece images: the "cburnett" set by
  [Colin M.L. Burnett](https://en.wikipedia.org/wiki/User:Cburnett), as packaged in Lichess's
  [chessground](https://github.com/lichess-org/chessground). The board styling in `ui/index.html`
  also borrows chessground's colours and highlights.
- Ideas from the chess programming community, listed in [docs/SOURCES.md](docs/SOURCES.md).
- Built by [GautamsGitHub](https://github.com/GautamsGitHub) with
  [Claude Code](https://claude.com/claude-code).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
