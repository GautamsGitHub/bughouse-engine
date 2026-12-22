# Parallel search: how strong engines scale, and what fits this engine

Research notes written on 2026-12-22, before Lazy SMP was tried. For what happened, see
[P-02](../experiments/P-02-lazy-smp.md). Citations were checked and corrected the same day.

Labels: **[src]** = taken from a cited source; **[ours]** = from this repo's results files;
**[inf]** = my own inference, not measured.

## Summary and ranked shortlist

**Where we are [ours].** `search_depth` splits only at the root. It also starts a new `thread::scope`
for each iteration, so every depth ends in a barrier. At 4 threads, depth 7 (before the new
pruning), utilisation is 0.69: 22% of thread time is spent waiting for root move 0 and 8% at the
tail of the iteration. Busy threads run at full speed, so the TT and the allocator are not the
problem. Our estimate is that root-only splitting caps any further gain near 1.4x. Three
root-level fixes have been tried: speculation (no gain), join (mixed results) and `pvhelp`
(1.05-1.10x).

**What strong engines do [src].** Nearly all of them have moved to Lazy SMP. Stockfish switched
from YBWC in Stockfish 7 (January 2016). In Lazy SMP every thread runs its own iterative deepening
from the root, with no split points and no waiting. The threads share only the lockless TT and
diverge through timing, depth staggering and per-thread heuristics. Lazy SMP is known to look
worse than YBW on time-to-depth, but it plays better at a given time. It is therefore tested with
Elo at fixed time, not with time-to-depth.

### 1. Lazy SMP behind an option (recommended)
- **Design.** Each thread runs the iterative-deepening loop on its own, keeping its own `Heuristics`
  and root order. All threads share the TT. Thread 0 is the main thread: it owns time control,
  `on_depth` output and the result, and it stops the helpers when it finishes. Odd-numbered
  helpers start one ply deeper, or skip depths, which is the Ethereal/Wasp/old-Stockfish style.
  Start with the simplest rule: report thread 0's result. Add Stockfish-style voting only if it
  is needed.
- **Expected gain.**
  - **[src]** Stockfish measured 8 threads vs 1 at +178 Elo at 60+0.6, about 82% of the gain from
    8x time. One small engine gained about 84 Elo at 4 threads (100 games, large error). Another
    was +88 Elo at 4 CPUs vs 1 on CCRL. (A third claim, about +190 Elo in fast self-play, was removed:
    the cited pages do not contain it.)
  - **[inf]** Our current setup already gives about 2.5x at 4 threads. Lazy SMP will probably
    *not* beat that on time-to-depth. If it helps, it will show up as Elo at fixed time.
- **Effort.** About 120-200 lines, mostly restructuring `search_with`/`search_depth`. The threads
  must stay alive across iterations, and each needs its own iterative-deepening state. Roughly
  half a day plus testing.
- **Risk to 1-thread results.** None if it is gated: with `threads == 1`, or with the option off,
  the code path stays exactly as it is now. Check this with `bench detail 6 1` (node counts must
  match).
- **Interaction with SYM and our pruning [inf].**
  - Each thread searches the full SYM tree on its own, so nothing about team minimax or the
    double-move plies changes.
  - Graded LMR and LMP make each thread's tree narrower and more order-dependent. That raises
    divergence between threads, which Lazy SMP relies on.
  - Bughouse drops transpose a lot, which also favours a shared-TT method.
  - Caveat: the TT is 16 MB in bench (64 MB in the UI) with 2-slot buckets. Four threads fill it
    about 4x faster, so test Lazy SMP at 64 MB.
- **Light test plan.**
  - (a) Check that 1-thread `bench detail 6 1` is unchanged.
  - (b) Report time-to-depth on positions10 at 4 threads for information only. A worse result here
    does *not* reject Lazy SMP.
  - (c) Play one 60-pair match at fixed time: lazy-4T vs root-split-4T, 64 MB.
  - Caveat: `bench match` appears to have no threads argument, so it needs a small harness change.
    Also, 4-thread engines with 1 worker already use 4-8 threads, which is at our usual
    limit of 5 threads. Run 1 worker, or allow more threads for this one run.

### 2. Simplified ABDADA on top of Lazy SMP (only if #1 disappoints)
- **Design [src: Kerrigan].** Every thread searches the whole tree. At each node the first move is
  searched unconditionally. Before each later move, the thread checks a small shared hash table
  of "moves currently being searched". If the move is in it, the thread defers it to the end. By
  the time the thread gets back to it, the result is usually a TT hit. A move that fails its null
  window is removed from the table early.
- **Expected gain.** Kerrigan reports "good parallel speedup" with this and cutoff checks; I could
  not read the exact figures. **[inf]** It should give better time-to-depth than plain Lazy SMP,
  because it cuts duplicate work.
- **Effort.** About 80-120 lines in the alphabeta move loop plus a small atomic table, roughly
  half a day. It touches the hot loop, so it must be gated on `threads > 1`.
- **Risk to 1-thread results.** None if gated.
- **Interaction with SYM and pruning [inf].** Deferral reorders moves, and LMR/LMP depend on the
  move index. Deferred moves would end up at late indices and get reduced or pruned. Fix this by
  using each move's original index for the reduction.
- **Light test plan.** Time-to-depth is a fair metric here, because the goal is the same tree,
  searched faster. Then one 60-pair match against #1.

### 3. YBWC split points inside alphabeta (not recommended now)
- **What it would gain [ours/src].** Our thread-scaling notes suggest splitting at PV nodes, the only way past the
  root cap while keeping a deterministic tree shape. YBWC/DTS give the best time-to-depth in
  theory: p^0.8 for chess-like trees (Finkel/Fishburn), about 11x on 16 CPUs in Feldmann's
  results.
- **Effort.** Highest of the three: split-point state, helpful masters, and abort propagation in
  team minimax with alpha/beta per team. That is several hundred lines and days of debugging.
- **Why not now [src].** Stockfish dropped this approach in favour of Lazy SMP. **[inf]** It
  conflicts with ongoing alphabeta changes, and the SYM double-move plies (no cutoff between
  same-team plies) make split-point bounds awkward.

### 4. Cheap tweaks to the current root split (diminishing returns)
Ideas: keep threads alive across iterations to remove the per-depth barrier, and let a thread that
finishes the tail start the next iteration's move 0 early. That could recover part of the 8% tail.
`pvhelp` already took most of what can be recovered from the 22% spent waiting on move 0.
**[inf]** Expect 1.05x at most. Not worth doing on its own.

**Top recommendation:** #1, Lazy SMP as an option, judged by one fixed-time match at 4 threads
rather than by time-to-depth.

**Main uncertainty:** Will Lazy SMP beat a root split that already reaches 2.5x at 4 threads?
- Chess data is measured against 1 thread, not against a root-split baseline.
- At low thread counts root splitting is decent, so the margin may be small and hard to see in 60
  pairs.
- First step (no code): re-measure root-split scaling with the new LMR/LMP defaults. The
  waiting-on-move-0 share may have changed, because move 0 is now relatively more expensive.

**`pvhelp` (tag `exp/P-03-pv-help`):** do not merge (1.05-1.10x, t2 d7 slightly worse). Two things are worth reusing:
the per-move abort flag pattern (`Ctx::abort`) and the utilisation instrumentation. The
instrumentation is the right diagnostic for any of the options above.

---

## Supporting notes

### Taxonomy [src: CPW Parallel Search, Shared Hash Table, YBWC, ABDADA, Lazy SMP]
- **Shared hash table.** All threads search the same root and communicate only through the TT.
  The classic version gave "little speedup on a mere 2 processors" but "NPS scaling is nearly
  perfect". The speedup comes from nondeterminism: the threads' trees diverge, so one thread's TT
  entries let another skip nodes.
  https://www.chessprogramming.org/Shared_Hash_Table
- **Lazy SMP** is the shared-hash-table method plus tweaks: depth variation, different root order,
  stopping helpers when the main thread finishes.
  - The term was coined by Julien Marcel (2012) and developed by Dan Homan (2013) and Martin
    Sedlak (the Cheng pseudocode: even-indexed helpers search depth+1).
  - CPW: it "scales surprisingly well up to 8 cores and beyond" but "seems worse than YBW in
    speedup concerning time to depth".
  - https://www.chessprogramming.org/Lazy_SMP
- **YBWC.** The eldest son must be fully searched before younger brothers are handed out. It needs
  good load balancing.
  - Finkel/Fishburn's analysis: p^0.5 for the "dumb" algorithm, p^0.8 for the "smart" one.
  - https://www.chessprogramming.org/Young_Brothers_Wait_Concept
  - https://www.chessprogramming.org/Parallel_Search
- **DTS** has the best known scalability, but few programs use it because it is hard to implement.
  https://www.chessprogramming.org/Parallel_Search
- **ABDADA** (Weill). All processors start at the root and keep a per-TT-entry `nproc` count.
  Phases: search the eldest son, then the sons nobody else is searching, then the rest. Tom
  Kerrigan's *Simplified ABDADA* replaces the TT field with a separate hash table of moves in
  progress.
  - https://www.chessprogramming.org/ABDADA
  - http://www.tckerrigan.com/Chess/Parallel_Search/Simplified_ABDADA/
- **Root splitting.** CPW has no dedicated measurements. Our own measurements ([ours]
  [thread-scaling.txt](../../results/thread-scaling.txt)) show the classic limits: waiting on the
  first move and the tail of each iteration.

### Stockfish [src]
- **History.** YBWC until Stockfish 6; Lazy SMP since Stockfish 7 (2016-01-02).
  https://www.chessprogramming.org/Stockfish
- **Depth variation over time.**
  - Old Stockfish: helpers skipped depths with the `SkipSize`/`SkipPhase` tables, compacted in a
    2017 commit by J. VandeVondele.
    https://nextchessmove.com/dev-builds/sf14/1810c4d758674dc4de288ca782851e52874f8908
  - PR #2482: when the last iteration is likely, the main thread searches the same depth again,
    which "still helps the other threads in lazy SMP".
    https://github.com/official-stockfish/Stockfish/pull/2482
  - Current master (read from `src/search.cpp`): every thread runs the same `rootDepth++` loop with
    no skip blocks. Helpers differ only slightly: the aspiration delta depends on `threadIdx % 8`,
    and null-move reduction varies with `threadIdx & 1`. Only the main thread does time
    management (`if (!mainThread) continue;`). Most of the divergence comes from timing and the
    shared TT.
    https://github.com/official-stockfish/Stockfish/blob/358d194869379c360bc59992efd73783fbd203ee/src/search.cpp
- **Thread voting** (`get_best_thread` in `src/thread.cpp`).
  - Each thread votes for its PV move with weight `score - minScore + 14`.
  - Decisive (mate/TB) scores take priority.
  - Otherwise the move with the most votes wins, with PV length as the tie-break.
  - https://github.com/official-stockfish/Stockfish/blob/358d194869379c360bc59992efd73783fbd203ee/src/thread.cpp
  - Berserk and PlentyChess use variants of this (CPW Lazy SMP page).
- **Histories.**
  - Per worker: main history, capture history, low-ply history.
  - Shared per NUMA node: continuation, pawn and correction histories (newer `sharedHistories`).
  - **[inf]** Per-thread histories (like ours) are the simple, proven default. Shared histories are
    a later refinement and need atomics.
- **TT races.** No locks. Stockfish comments "always check the validity of the TT value because of
  access races" and checks `is_valid(ttData.value)`. Our XOR-check slots (Hyatt's lockless trick)
  already give the same guarantee: a torn write fails the key check.
- **Measured scaling**
  (https://isip.piconepress.com/projects/ai_chess/resources/pro_player_models/data_processing/stockfish/wiki/Useful-data.md,
  a mirror of the Stockfish wiki):
  - 8 threads vs 1 at 60+0.6: +178.6 ±14. 1 thread at 8x time: +217.9. About 82% efficiency.
  - 8 threads vs 1 at 10+0.1: +327. About 83% efficiency.
- **Time-to-depth vs Elo** (talkchess "Time to depth concerns", 2016,
  http://www.talkchess.com/forum/viewtopic.php?t=61131):
  - Stockfish's time-to-depth at 24 threads was only 3-4x faster than 1 thread.
  - Replies (Apostol, Corbit): Lazy SMP "is not conducive for time to depth tests"; it "does not
    get as deep as YBW, but it plays better".
  - Robert Hyatt argued that the extra width is just search overhead.
  - **[inf] Why the two measures differ.**
    - Helpers fill the TT with deeper or differently ordered results. The main thread's tree at a
      given depth then gets wider: fewer wrongly pruned or reduced lines, and better move
      ordering from TT moves. It also sometimes reaches depth d+1 early through a helper's entries.
    - Time-to-depth counts only the "same depth" part and misses the quality gain. With heavy
      LMR/LMP, as we now have, "depth d" is a weak proxy for strength, so this gap grows.

### Other engines [src]
- **Ethereal** and Wasp stagger helper depths (Winter release notes, which copy the idea):
  https://www.talkchess.com/forum3/viewtopic.php?p=782969
- **Small-engine reports.** One engine gained about 84 Elo at 4 threads over 100 games, and another was
  +88 at 4 CPUs on CCRL. (Two more figures, +122 vs +117 for staggered depths and about +190 in fast
  self-play, were removed: the cited pages do not contain them.)
  - https://talkchess.com/viewtopic.php?p=856297
- **Rust engines.** Pounce and Laura list "lockless TT + Lazy SMP". (Littlewing
  was also cited here for storing entries as pairs of `AtomicU64`; its current source does not show that.)
  - https://docs.rs/crate/pounce/latest
  - https://github.com/HansTibberio/Laura
  - **[inf]** The idiomatic Rust shape:
    - `std::thread::scope` once per *search*, not per depth.
    - A shared `AtomicBool` stop flag and an `Arc`/borrowed TT.
    - Per-thread owned heuristics.
    - The main thread publishes results.

  The pieces we already have fit this directly.
- **Crazyhouse/variants.** I found nothing variant-specific on alpha-beta threading.
  - Fairy-Stockfish inherits Stockfish's Lazy SMP (**[inf]** from the codebase lineage; I did not
    verify its thread code).
  - CrazyAra is MCTS with neural-network batching (https://github.com/QueensGambit/CrazyAra/wiki/Engine-settings),
    so it is not relevant.
  - **[inf]** Variant-specific points for us:
    - High branching factor (100+ drops) makes each thread's tree wide and order-sensitive, which
      helps divergence.
    - Many transpositions among drops help a shared TT.
    - Both point toward shared-TT methods.

### Pitfalls to plan for
- **Nondeterminism [src].** Any multi-threaded method gives different moves from run to run.
  Single-thread results must stay identical, so gate everything on `threads > 1`. Tests and
  exactness checks run at 1 thread.
- **TT pressure [inf].** Four threads write about 4x as many entries. Our first slot uses
  "deepest or new generation" and the second "always replace", which is fine. Bench at 16 MB may
  understate Lazy SMP, so use 64 MB as the UI does.
- **Stopping and partial results [src+inf].**
  - Only the main thread's completed (or voted) result should be reported.
  - Stockfish marks loss scores from aborted searches as inexact (`recover_aborted_multipv` in `search.cpp`).
  - Our `parity`/`leaf_ok` logic should run only on the main thread's iterations.
- **Testing [src].** Engines judge SMP by Elo at fixed time (Stockfish 8T vs 1T, efficiency vs
  doubled time), not by time-to-depth. Time-to-depth needs many positions and medians to mean
  anything (gordonr, thread 61131). Time-to-depth is the right metric only for methods that keep
  the tree the same (root split, YBWC, ABDADA).
