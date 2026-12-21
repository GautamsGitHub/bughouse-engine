"""Pentanomial summary of ablate --log files: python3 pairs.py <log.tsv> ..."""
import sys, math, collections
games = collections.defaultdict(dict)
for f in sys.argv[1:]:
    for line in open(f):
        name, o, team, pts, plies = line.split('\t')
        games[name][(int(o), int(team))] = (int(pts), int(plies))

def elo(s):
    s = min(max(s, 1e-6), 1 - 1e-6)
    return -400 * math.log10(1 / s - 1)

for name, g in games.items():
    pairs = []
    t1 = []
    for (o, team), (p, _) in g.items():
        if team == 1 and (o, 2) in g:
            pairs.append((p, g[(o, 2)][0]))
    n = len(pairs)
    if n < 2:
        continue
    ps = [(a + b) / 4 for a, b in pairs]
    s = sum(ps) / n
    var = sum((x - s) ** 2 for x in ps) / n
    se = math.sqrt(var / n)
    penta = [0] * 5
    for a, b in pairs:
        penta[a + b] += 1
    # team 1 win rate (regardless of engine): cand as team1 pts a, cand as team2 b -> team1 wins = a/2 + (2-b)/2
    t1 = sum(a / 2 + (2 - b) / 2 for a, b in pairs) / (2 * n)
    los = 0.5 * (1 + math.erf((s - 0.5) / max(se, 1e-9) / math.sqrt(2)))
    print(f"{name:<46} pairs {n:4} score {s:.3f} Elo {elo(s):+5.0f} +/- {(elo(s+1.96*se)-elo(s-1.96*se))/2:3.0f} LOS {100*los:5.1f}% penta {penta} team1 {100*t1:.0f}%")
