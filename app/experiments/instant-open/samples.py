"""Generate identical desktop inputs and larger core-only samples."""
from pathlib import Path
import sys

root = Path(sys.argv[1])
root.mkdir(exist_ok=False)
for size, names in [(100 * 1024, ['baseline', 'direct']), (1024**2, ['1m']), (10 * 1024**2, ['10m']), (100 * 1024**2, ['100m'])]:
    data = bytearray(b'# JustMD Probe\n\n')
    block = ('A short paragraph with **emphasis**, 中文与 English 混排。\n\n' * 12).encode()
    while True:
        section = f'## Section {len(data)}\n\n'.encode() + block
        if len(data) + len(section) > size:
            break
        data.extend(section)
    data.extend(b'x' * (size - len(data)))
    for name in names:
        (root / f'probe-{name}.md').write_bytes(data)
