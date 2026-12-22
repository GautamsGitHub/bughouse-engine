# Working on this engine

A bughouse engine in Rust that searches both boards as one game with a fixed turn order.

**Read first:** [README.md](README.md) for the model, [docs/DESIGN.md](docs/DESIGN.md) for how it
works, then [docs/IDEAS.md](docs/IDEAS.md) for what has been tried and what looks promising. Read an
idea's experiment page before touching that area.

## Commands
- Build: `cargo build --release`. Test: `cargo test --release` (about 2 minutes after a change).
- Speed and node counts: `target/release/bench detail bench/positions10.txt 7 1`. Set `BENCH_OPTS` to
  try search options.
- Match between option sets:
  `target/release/bench match openings/balanced1000-sym.txt 120 80 5 300 <optsA> <optsB>`
  (120 games = 60 pairs, 80 ms per move, 5 workers, 300 plies at most).
- Evaluation matches at fixed depth: `target/release/ablate`; usage is at the top of
  `src/bin/ablate.rs`.
- Drop tactics:
  `cargo test --release --test qchecks --test deep_tactics -- --ignored --nocapture`

## Resource limits
- The development machine has under 4 GB of RAM available. Set `CARGO_BUILD_JOBS=3` when builds run in parallel.
- Keep testing light: about 60 pairs per match, a 10-minute timeout per command, 5 workers at most.

## The loop
1. Read `docs/IDEAS.md`. Pick an idea or add one with a new ID.
2. Build it on a branch, behind an option that is off by default. Anything that changes fixed-depth
   scores must also be off in `Options::exact()`.
3. Check that the default's node counts are unchanged, then measure nodes, time and drop tactics.
   Play a match if it looks worthwhile.
4. Write `docs/experiments/<ID>-<name>.md` and put the raw numbers in `results/`. Failures get a page
   too. Follow [results/README.md](results/README.md) for what to record.
5. Update the table in `docs/IDEAS.md`.

A default changes only for a clear win. 60 pairs resolve only about ±45 Elo, so also check drop
tactics, and confirm a promising first match on other openings or at another time per move. If a
range includes zero, write "probably", never "proven".

## Branches and tags
- Keep commit messages short: what changed, why, and the headline result with its range. Conditions,
  tables and interpretation go on the experiment page.
- Merge adopted code and reusable tooling. Write-ups always go on `main`, whatever the outcome.
- Other code gets an annotated tag `exp/<ID>-<name>` whose message is a one-line verdict. Push the
  tag explicitly, then delete the branch.
- Tags never move. A retry gets a new one, for example `exp/P-02b-lazy-smp`.
- List them with `git tag -n -l 'exp/*'`. Inspect one with `git diff main...exp/<ID>-<name>`.

## Compatibility
**Compatibility:** This engine is changing quickly, and backward compatibility is not a priority.
Change or remove options, file formats and internal APIs when that makes the engine better or simpler.
Don't add shims or keep old code paths just so old results can be replayed. Update everything in the
repo that uses what you changed, and say what broke in the commit message. Exception: keep standard
UCI behaviour, because chess GUIs and match tools depend on it.

**Old results:** Files in `results/` are historical records. They may not be reproducible with current
code, and their format may differ from what we record now. Don't convert old results or edit their
numbers. Check a result's commit and conditions before comparing it with a new one.

## Vendored shakmaty
`vendor/shakmaty` is version 0.30.3 with local changes, listed in `vendor/shakmaty/CHANGES.md`. To
upgrade, copy in the new version and re-add them. The move order of the added generators must match
`legal_moves`; debug builds check this. Date any new change in that file.
