"""Render a local offline page next to the checked screenshots."""

import json
from pathlib import Path
from tables import read, variants, samples

here = Path(__file__).resolve().parent
summary = read("summary")
idle = read("idle-baseline")
assert len(summary) == 20 and len(idle) == 244
series = {}
for s in ("1k", "baseline", "1m", "10m", "100m"):
    rows = [r for r in summary if r["sample"] == s]
    assert [r["variant"] for r in rows] == variants
    series[samples[s]] = rows
mem = [
    round(
        float(
            next(r for r in idle if r["variant"] == v and r["second"] == "60")[
                "uss_MiB"
            ]
        ),
        1,
    )
    for v in variants
]
data = json.dumps(dict(series=series, mem=mem), ensure_ascii=False)
html = (
    (here / "page.template.html").read_text(encoding="utf8").replace("DATA_HERE", data)
)
(here / "results/index.html").write_text(html, encoding="utf8")
