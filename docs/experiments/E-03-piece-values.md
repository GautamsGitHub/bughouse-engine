# E-03: Compressed piece values

**Status:** inconclusive, off, 2026-12-21

## Idea

In bughouse the pieces are closer in value than in chess. Multi-variant Stockfish's crazyhouse values are
about 100:300:302:415:589, and bughouse players often use 1:2:2:2:4 (see [SOURCES](../SOURCES.md)).

## What we did

Made piece values a weight (88d8890) and tried two sets against the default 100:320:330:500:900.

## Conditions

Depth 3 with ablate's stand-pat search, `skew`, `balanced1000.txt`.

## Result

| Values | Pairs | Elo |
|---|---|---|
| 100:300:300:450:800 | 100 | +31 ± 35 |
| 100:300:300:450:800 together with E-02 | 100 (fresh) | +31 ± 40, no more than E-02 alone |
| 100:300:300:415:590 | 60 | +12 ± 48 |

Raw data: [ablation-d3-standpat.txt](../../results/ablation-d3-standpat.txt),
[eval-quickwins.txt](../../results/eval-quickwins.txt).

## Confidence

Low. Every estimate is positive, but every range includes zero.

## Still comparable?

Partly: old turn order, fixed depth, not the engine's own search.

## When to retry

With 200 pairs or more under `sym`. Also try 100:250:250:300:500, and the same ratios scaled up.
