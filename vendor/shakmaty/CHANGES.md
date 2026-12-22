# Local changes to shakmaty

This is a modified copy of [shakmaty 0.30.3](https://crates.io/crates/shakmaty/0.30.3) by Niklas
Fiekas, licensed GPL-3.0-or-later (see `LICENSE`). Changes made for bughouse-engine:

- **2026-12-21:** added `Crazyhouse::pockets_mut`, mutable access to the pockets.
- **2026-12-22:** `Chess::capture_moves` now generates captures directly, in the same order as before,
  instead of filtering all legal moves. `Crazyhouse::capture_moves` uses it.
- **2026-12-22:** added `Crazyhouse::board_moves`, the legal moves without drops.
- **2026-12-21:** left out the tests, benchmarks, changelog and packaging files, and removed the test
  and benchmark entries from `Cargo.toml`.

All code changes are in `src/position.rs`, marked "Local patch (bughouse engine)" except for the
one-line `Crazyhouse::capture_moves`. Everything else in `src/` is identical to the published version.
