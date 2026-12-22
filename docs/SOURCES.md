# Sources

What we read, who wrote it, and what we used it for. Links were opened on 2026-12-22. Links to code
are pinned to a commit. The full discussion is in the two reports under [research/](research/).

Most of the search uses techniques that are common knowledge in chess programming (transposition
tables, PVS, late-move reductions, futility and so on). Where no source is named, we did not record
one. No engine code was copied: the evaluation terms inspired by other engines were written for this
one, with different weights.

## Code and images included in this repository

| Source | Author | License | Used for |
|---|---|---|---|
| [shakmaty 0.30.3](https://crates.io/crates/shakmaty/0.30.3) | Niklas Fiekas | GPL-3.0-or-later | chess and crazyhouse rules, in `vendor/shakmaty` with [local changes](../vendor/shakmaty/CHANGES.md) |
| ["cburnett" pieces](https://github.com/lichess-org/chessground/blob/b4f605018e1043640c917e82a74b214cb58e4a05/assets/chessground.cburnett.css) | Colin M.L. Burnett, packaged by Lichess | images [GPL-2.0-or-later](https://github.com/lichess-org/lila/blob/master/COPYING.md); chessground GPL-3.0-or-later | `ui/pieces.css`, an exact copy |
| [chessground styles](https://github.com/lichess-org/chessground/blob/b4f605018e1043640c917e82a74b214cb58e4a05/assets/chessground.brown.css) | Lichess contributors | GPL-3.0-or-later | colours and highlights in `ui/index.html` |

## Bughouse and crazyhouse

| Source | Author | What it says | Used for |
|---|---|---|---|
| [Multi-variant Stockfish, `types.h`](https://github.com/ddugovic/Stockfish/blob/8a59ec9844987ca493106465de9029b6ec59b574/src/types.h#L402) | Daniel Dugovic and the Stockfish developers | crazyhouse piece values, closer together than in chess | E-03 |
| [Multi-variant Stockfish, `evaluate.cpp`](https://github.com/ddugovic/Stockfish/blob/8a59ec9844987ca493106465de9029b6ec59b574/src/evaluate.cpp#L1112) | same | squares for safe drop checks, and pieces in hand, raise king danger | E-07, E-09 |
| [Fairy-Stockfish, `evaluate.cpp`](https://github.com/fairy-stockfish/Fairy-Stockfish/blob/4779441312a5ddfbee5e340ce46a6b95d23cd421/src/evaluate.cpp#L811) | Fabian Fichter and contributors | for two-board games: "virtual" drop checks, and a large penalty when the king has no flight square | E-10, E-11, E-12, E-13 |
| [Weak and strong pieces in bughouse](https://www.chess.com/blog/Sorsi/weak-and-strong-pieces-in-bughouse) | Sorsi (chess.com) | N, B, R = 2 and Q = 4 pawns; two pieces slightly better than a queen | E-03 |
| [Bughouse tips and tricks, part II](https://www.chess.com/blog/23Dragons/bughouse-tips-tricks-bughouse-part-ii) | 23Dragons (chess.com) | rooks and queens lose power on cramped boards | E-03 |
| [Bughouse strategy](https://www.unix-ag.uni-kl.de/~chess/gicshelp/node170.html) | unnamed; an old chess-server help file | weak squares by the king, knight checks, keeping pieces in hand, castling "generally bad" | E-08, E-09, E-10 |
| [Bughouse chess](https://en.wikipedia.org/wiki/Bughouse_chess) | Wikipedia editors | rules; pieces in reserve are equally mobile, so pawns gain and queens and rooks lose | E-03, E-08 |
| [Piece drops and horizon effect](https://talkchess.com/viewtopic.php?p=534072) | H.G. Muller and Daniel Shawul (TalkChess, 2013) | drops searched last; Shawul keeps them out of quiescence but calls them important when chasing a king | Q-04, S-13, E-15 |

## Parallel search

| Source | Author | What it says | Used for |
|---|---|---|---|
| [Lazy SMP](https://www.chessprogramming.org/Lazy_SMP) | Chess Programming Wiki | every thread searches the whole tree and shares the table; coined by Julien Marcel, developed by Daniel Homan and Martin Sedlak | P-02 |
| [Parallel search](https://www.chessprogramming.org/Parallel_Search), [YBWC](https://www.chessprogramming.org/Young_Brothers_Wait_Concept), [ABDADA](https://www.chessprogramming.org/ABDADA), [Shared hash table](https://www.chessprogramming.org/Shared_Hash_Table), [Stockfish](https://www.chessprogramming.org/Stockfish) | Chess Programming Wiki | overview of the methods; Stockfish moved from YBWC to Lazy SMP in version 7 | P-01 to P-06 |
| [Simplified ABDADA](http://www.tckerrigan.com/Chess/Parallel_Search/Simplified_ABDADA/) | Tom Kerrigan | a small table of moves being searched replaces per-node counters | P-04 |
| [Stockfish `search.cpp`](https://github.com/official-stockfish/Stockfish/blob/358d194869379c360bc59992efd73783fbd203ee/src/search.cpp), [`thread.cpp`](https://github.com/official-stockfish/Stockfish/blob/358d194869379c360bc59992efd73783fbd203ee/src/thread.cpp#L335) | the Stockfish developers | how helpers differ, and how threads vote on the move | P-02 |
| [Stockfish useful data](https://isip.piconepress.com/projects/ai_chess/resources/pro_player_models/data_processing/stockfish/wiki/Useful-data.md) | Stockfish wiki (a mirror) | 8 threads vs 1: +178.6 ± 14.0 at 60+0.6 | P-02 |
| [Time to depth concerns](http://www.talkchess.com/forum/viewtopic.php?t=61131) | Carl Bicknell, Edsel Apostol, Dann Corbit, Robert Hyatt ("bob") and others (TalkChess, 2016) | time to depth understates Lazy SMP; Hyatt calls the extra width overhead | P-02 |
| [Laziest Lazy SMP](https://talkchess.com/viewtopic.php?p=856297) | Ian Mitchell, "JVMerlino" and others (TalkChess, 2020) | small engines' gains at 4 threads: about +84 (100 games) and +88 | P-02 |
| [Winter release notes](https://www.talkchess.com/forum3/viewtopic.php?p=782969) | "jorose" (TalkChess, 2018) | helpers skip depths, as in Wasp and Ethereal | P-02 |
| [Laura](https://github.com/HansTibberio/Laura), [Pounce](https://docs.rs/crate/pounce/latest) | their authors | Rust engines using a lockless table and Lazy SMP | P-02 |

## Not verified

The first version of the parallel-search report made these claims, and the pages it cites do not
support them. They are marked in the report and nothing here relies on them:
- about +190 Elo at 4 threads in fast self-play, and +122 vs +117 for staggered depths
- Littlewing storing table entries as pairs of `AtomicU64`
- Stockfish noting that aborted depth-1 helper searches give inexact mate scores
