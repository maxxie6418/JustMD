"""Repeat incomplete cold process groups. Never merge a shared host as cold."""

import bench
from compare import variants, measure, root, csv, mss, time
from residual import sample

with (root / "desktop.csv").open() as f:
    data = list(csv.DictReader(f))
with mss.MSS() as bench.screen, (root / "extra.csv").open("x", newline="") as out:
    writer = csv.DictWriter(out, data[0].keys(), extrasaction="ignore")
    writer.writeheader()
    for s in dict.fromkeys(r["sample"] for r in data):
        for v in variants:
            n = sum(
                r["sample"] == s
                and r["variant"] == v
                and int(r["run"]) > 0
                and (v not in ("A", "B") or int(r["n"]) > 1)
                for r in data
            )
            for i in range(20 - n):
                time.sleep(3)
                assert not list(sample()), "Lab WebView host still running"
                row = measure(v, s, 21 + i)
                writer.writerow(row)
                out.flush()
                print(row, flush=True)
                assert v not in ("A", "B") or row["n"] > 1
