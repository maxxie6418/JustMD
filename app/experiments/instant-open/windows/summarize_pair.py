"""Summarize round two without depending on a local build directory."""

import csv, math, statistics as st, json
from pathlib import Path

here = Path(__file__).resolve().parent / "round2"


def read(name):
    with (here / f"{name}.csv").open(encoding="utf8") as f:
        return list(csv.DictReader(f))


def summarize(rows, key):
    values = sorted(float(r[key]) for r in rows)
    return [round(st.median(values), 2), values[math.ceil(0.95 * len(values)) - 1]]


def group(rows, s, v):
    return [
        r for r in rows if r["sample"] == s and r["variant"] == v and int(r["run"]) > 0
    ]


def main():
    desktop = read("pairs") + read("small")
    mem = read("memory")
    data = {}
    with (here / "summary.csv").open("w", newline="", encoding="utf8") as f:
        keys = [
            "response",
            "layout",
            "visible",
            "scroll",
            "ready",
            "ready_MiB",
            "return_MiB",
            "exit",
        ]
        wr = csv.writer(f)
        wr.writerow(
            ["sample", "variant", "n"]
            + [k + "_" + suffix for k in keys for suffix in ("median", "p95")]
            + ["peak_median_MiB", "idle_60s_MiB"]
        )
        for s in ("100m", "10m", "1m", "baseline"):
            data[s] = {}
            for v in ("C2", "C3"):
                rows = group(desktop, s, v)
                n = 20 if s in ("100m", "10m") else 5
                assert sorted(int(r["run"]) for r in rows) == list(range(1, n + 1))
                assert all(r["end_ok"] == r["home_ok"] == "1" for r in rows)
                result = {key: summarize(rows, key) for key in keys}
                peak = idle = None
                if n == 20:
                    samples = group(mem, s, v)
                    assert len(samples) == 6
                    peak = summarize(samples, "peak_MiB")[0]
                    if s == "100m":
                        idle = float(
                            next(
                                r["last_MiB"]
                                for r in mem
                                if r["sample"] == s
                                and r["variant"] == v
                                and r["dwell_sec"] == "60"
                            )
                        )
                wr.writerow(
                    [s, v, n, *[x for key in keys for x in result[key]], peak, idle]
                )
                data[s][v] = dict(**result, peak=peak, idle=idle)
    page = (here.parent / "c3.template.html").read_text(encoding="utf8")
    (here / "index.html").write_text(
        page.replace("DATA_HERE", json.dumps(data)), encoding="utf8"
    )


if __name__ == "__main__":
    main()
