"""Summarize per-run differences rather than subtracting unrelated percentiles."""
import csv
from math import ceil
from statistics import median
import sys

for file in sys.argv[1:]:
    print(file)
    with open(file) as data:
        rows = [r for r in csv.DictReader(data) if int(r['run'])]
    for name in sorted({r['variant'] for r in rows}):
        subset = [r for r in rows if r['variant'] == name]
        totals = sorted(float(r['layout_ms']) for r in subset)
        print(name, len(totals), 'median', round(median(totals), 2),
              'p95', totals[ceil(len(totals)*.95)-1], 'hidden', sum(r['visibility']=='hidden' for r in subset))
        for start, end in [(None, 'request_ms'), ('request_ms', 'response_ms'), ('response_ms', 'layout_ms')]:
            elapsed = [float(r[end]) - (float(r[start]) if start else 0) for r in subset]
            print(end, round(median(elapsed), 2))
