"""Time only the isolated probe binary and stop each launched child after sampling."""
import csv
from pathlib import Path
import selectors
import subprocess
import sys
import time

root = Path(sys.argv[1]).resolve()
binary = root / 'app/target/release/justmd'
stages = ['main', 'setup', 'request', 'response', 'layout', 'frame', 'settled']
writer = csv.writer(sys.stdout, lineterminator='\n')
writer.writerow(['variant', 'run', *[s + '_ms' for s in stages]])


def measure(name):
    path = root / 'samples' / f'probe-{name}.md'
    assert path.is_file()
    start = time.perf_counter()
    child = subprocess.Popen([binary, path], stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, bufsize=0)
    try:
        marks = {}
        with selectors.DefaultSelector() as poll:
            poll.register(child.stderr, selectors.EVENT_READ)
            while 'settled' not in marks and 'hidden' not in marks:
                if not poll.select(max(0, start + 8 - time.perf_counter())):
                    raise TimeoutError(marks)
                line = child.stderr.readline()
                if not line:
                    raise RuntimeError(marks)
                if line.startswith(b'PROBE '):
                    marks[line.decode().strip().split(" ", 1)[1]] = round(1000 * (time.perf_counter() - start), 2)
                else:
                    sys.stderr.buffer.write(line)
        return [marks[s] for s in stages[:5]] + [marks.get(s, '') for s in stages[5:]]
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=3)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
        time.sleep(0.4)


for run in range(int(sys.argv[2]) + 1):
    for name in (['baseline', 'direct'] if run % 2 == 0 else ['direct', 'baseline']):
        writer.writerow([name, run, *measure(name)])
        sys.stdout.flush()
