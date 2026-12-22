# bughouse-engine

_Contains vibe coding_

A bughouse chess engine in Rust, with a UCI interface and a small browser UI for playing against it.

Bughouse is played by two teams of two on two boards. A piece you capture goes to your partner, who
may drop it on their own board instead of making a move.

## The model

The engine searches both boards as **one game with a fixed turn order**. By default the order is
A-White, B-White, A-Black, B-Black, repeating. Team 1 is A-White and B-Black; team 2 is B-White and
A-Black. One engine plays both seats of a team.

This leaves out the real-time side of bughouse:
- **Clocks:** there are none, so there is no time pressure and no flagging.
- **Sitting:** a player cannot wait for a piece. A checkmate ends the game even if the partner could
  have supplied a blocking piece a moment later.
- **Partner talk:** not needed, because one search decides for both seats.

Treat it as an analysis engine for a simplified game, not as a bot for live bughouse servers.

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

Open http://localhost:8080. You play one whole team. The engine thinks without a limit and plays when
you press "Move now". To choose the port, threads and hash size in MB:
`cargo run --release --bin ui -- 8080 4 64`.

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
- Options: `Threads`, `Hash` (MB), `SeatOrder` (`sym`, `skew`, `mix`) and `SearchOptions`, a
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

- The fixed turn order, as described above.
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
