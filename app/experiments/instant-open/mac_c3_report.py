"""Recompute tables for the Mac lab from independent timing and footprint runs."""
import csv
import json
import sys
from math import ceil
from pathlib import Path
from statistics import median

assets = Path(__file__).resolve().parent / 'mac-c3'
root = Path(sys.argv[1]) if len(sys.argv)>1 else assets
samples = {'baseline': '100 KiB', '1m': '1 MiB', '10m': '10 MiB', '100m': '100 MiB',
           'mixed': '8.84 MiB 混排'}
metrics = ['request_ms', 'response_ms', 'layout_ms', 'ordered_ms', 'ready_ms', 'both_ms']
memory = ['peak_MiB', 'after_2s_MiB']


def read(name):
    with (root / name).open(encoding='utf-8') as source:
        return list(csv.DictReader(source))


def group(data, key, variant, n):
    rows = [r for r in data if r['sample'] == key and r['variant'] == variant]
    assert sorted(int(r['run']) for r in rows) == list(range(n+1))
    expected = 'full' if variant == 'C2' else 'fallback' if key == 'mixed' else 'fast'
    assert all(r['path'] == expected for r in rows)
    return [row for row in rows if int(row['run'])]


def summary():
    timing = read('timing.csv') + read('mixed.csv')
    footprints = read('memory.csv')
    print('Window state including warmup:', sorted({r['visibility'] for r in timing}))
    data = {}
    with (root / 'summary.csv').open('w', encoding='utf-8', newline='') as fp:
        writer = csv.writer(fp, lineterminator='\n')
        writer.writerow(['sample', 'variant', 'path', 'n'] +
                        [k+'_'+stat for k in metrics for stat in ('median','p95')] +
                        ['memory_n', *memory])
        for key, name in samples.items():
            data[key] = {'name': name}
            for v in ('C2', 'C3'):
                runs = group(timing, key, v, 20)
                for row in runs:
                    row['both_ms'] = max(float(row['ordered_ms']), float(row['ready_ms']))
                result = {}
                for k in metrics:
                    values = sorted(float(row[k]) for row in runs)
                    result[k] = [round(median(values), 2), values[ceil(.95*len(values))-1]]
                mem = group(footprints, key, v, 6) if key in ('10m', '100m') else []
                for k in memory:
                    result[k] = round(median(float(row[k]) for row in mem), 2) if mem else None
                data[key][v] = result
                writer.writerow([key, v, runs[0]['path'], len(runs)] +
                                [x for k in metrics for x in result[k]] +
                                [len(mem)] + [result[k] for k in memory])
    return data


if __name__ == '__main__':
    template = (assets / 'template.html').read_text(encoding='utf-8')
    (root / 'index.html').write_text(template.replace('DATA_HERE', json.dumps(summary())),
                                     encoding='utf-8')
