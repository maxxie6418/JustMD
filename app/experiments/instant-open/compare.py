"""Alternate three fresh processes, timing a common synthetic document through layout."""
import csv
import os
from pathlib import Path
import selectors
import subprocess
import sys
import time

sample, baseline, optimized, reader = map(Path, sys.argv[1:5])
assert sample.read_bytes().startswith(b'# JustMD Probe\n')
variants = [('baseline', baseline), ('optimized', optimized), ('native', reader)]
if '--pair' in sys.argv:
    variants = [('optimized', optimized), ('viewport', reader)]
writer = csv.writer(sys.stdout, lineterminator='\n')
stages = ['main', 'setup', 'request', 'response', 'layout']
writer.writerow(['variant', 'run', *[s+'_ms' for s in stages], 'visibility'])


def measure(name, binary):
    marks = {}
    env = dict(os.environ, JUSTMD_PROBE='1')
    env.pop('JUSTMD_FULL_LAYOUT', None)
    if name == "native":
        env["JUSTMD_FULL_LAYOUT"] = "1"
    start = time.perf_counter()
    with subprocess.Popen([binary, sample], env=env, stderr=subprocess.PIPE,
                          stdout=subprocess.DEVNULL, bufsize=0) as child:
        try:
            with selectors.DefaultSelector() as poll:
                poll.register(child.stderr, selectors.EVENT_READ)
                while True:
                    if not poll.select(max(0, start + 10 - time.perf_counter())):
                        raise TimeoutError(marks)
                    line = child.stderr.readline()
                    if not line:
                        raise RuntimeError(marks)
                    if not line.startswith(b'PROBE '):
                        sys.stderr.buffer.write(line)
                        continue
                    stage = line.decode().strip().split(' ', 1)[1]
                    marks[stage] = round((time.perf_counter()-start)*1000, 2)
                    if stage in ('hidden', 'visible', 'settled'):
                        return [marks[s] for s in stages] + [stage]
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
            time.sleep(0.35)


for run in range(int(sys.argv[5])+1):
    i = run % len(variants)
    for name, binary in variants[i:] + variants[:i]:
        writer.writerow([name, run, *measure(name, binary)])
        sys.stdout.flush()
