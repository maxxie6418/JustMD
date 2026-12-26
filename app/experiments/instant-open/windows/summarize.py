import csv, statistics as st, math, sys
from pathlib import Path

root = Path(__file__).resolve().parents[3] / "target/winlab"


def pct(values, p):
    return sorted(values)[math.ceil(len(values) * p) - 1]


def summarize(folder):
    rows = list(csv.DictReader((folder / "desktop.csv").open()))
    if (folder / "extra.csv").exists():
        rows += list(csv.DictReader((folder / "extra.csv").open()))
    # A retained WebView host can be reused after an earlier failed close.
    rows = [r for r in rows if r["variant"] not in ("A", "B") or int(r["n"]) > 1]
    with (folder / "summary.csv").open("w", newline="") as out:
        w = csv.writer(out)
        keys = [
            "main",
            "setup",
            "request",
            "response",
            "layout",
            "visible",
            "scroll",
            "group",
            "exit",
        ]
        w.writerow(
            ["sample", "variant", "runs", "scroll_ok", "remaining"]
            + [k + "_" + suffix for k in keys for suffix in ["median", "p95"]]
        )
        for s in dict.fromkeys(r["sample"] for r in rows):
            for v in ["A", "B", "C1", "C2"]:
                group = [
                    r
                    for r in rows
                    if r["sample"] == s and r["variant"] == v and int(r["run"])
                ]
                result = [
                    s,
                    v,
                    len(group),
                    sum(bool(r["scroll"]) for r in group),
                    sum(int(r["remaining"]) for r in group),
                ]
                for k in keys:
                    vals = [float(r[k]) for r in group if r[k]]
                    result.extend(
                        [round(st.median(vals), 2), pct(vals, 0.95)]
                        if vals
                        else ["", ""]
                    )
                w.writerow(result)
                print(*result[:5], *result[13:])


if __name__ == "__main__":
    summarize(Path(sys.argv[1]) if len(sys.argv) > 1 else root)
