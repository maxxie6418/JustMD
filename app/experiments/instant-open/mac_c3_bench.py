"""Alternate fresh AppKit C2 and C3 processes. CSV on stdout, summary on stderr.

Run 0 warms each variant and stays in the CSV only. Run --memory separately:
sample the launched reader's physical footprint every ~5 ms until 2 s after
both window ordering and session readiness. Brief peaks can be missed.
"""
import argparse
import csv
import ctypes
from contextlib import ExitStack
from math import ceil
import os
from pathlib import Path
import selectors
from statistics import median
import subprocess
import sys
from time import perf_counter, sleep

STAGES = ('main', 'setup', 'request', 'response', 'layout', 'ordered', 'ready')
SAMPLES = ('baseline', '1m', '10m', '100m')


class Usage(ctypes.Structure):
    # Darwin sys/resource.h, struct rusage_info_v0, flavor RUSAGE_INFO_V0.
    _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [
        (field, ctypes.c_uint64) for field in
        'user system idle_wakeups wakes pageins wired resident phys_footprint start exit'.split()
    ]


def usage_reader():
    rusage = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True).proc_pid_rusage
    rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.POINTER(Usage)]
    rusage.restype = ctypes.c_int

    def usage_for(pid):
        usage = Usage()
        if rusage(pid, 0, ctypes.byref(usage)) != 0:
            code = ctypes.get_errno()
            raise OSError(code, os.strerror(code), f'proc_pid_rusage({pid})')
        return usage

    if usage_for(os.getpid()).phys_footprint <= 0:
        raise RuntimeError('Invalid physical footprint')
    return usage_for


def collect(child, start, timeout, footprint):
    marks = {}
    pending = b''
    deadline = start + timeout
    finish = None
    peak = peak_ms = count = 0
    with selectors.DefaultSelector() as poll:
        poll.register(child.stderr, selectors.EVENT_READ)
        while True:
            now = perf_counter()
            if footprint:
                size = footprint(child.pid)
                count += 1
                if size > peak:
                    peak, peak_ms = size, 1000 * (now - start)
            if finish and now >= finish:
                break
            if not finish and now >= deadline:
                raise TimeoutError(marks)
            wait = (finish or deadline) - now
            if not poll.select(min(wait, .005) if footprint else wait):
                continue
            data = os.read(child.stderr.fileno(), 65536)
            if not data:
                raise RuntimeError(f'Reader exited before completion: {marks}')
            received = perf_counter()
            *lines, pending = (pending + data).split(b'\n')
            for line in lines:
                if line.startswith(b'PROBE '):
                    marks.setdefault(line[6:].strip().decode(), received)
                else:
                    sys.stderr.buffer.write(line + b'\n')
            if not finish and all(s in marks for s in STAGES) and ('hidden' in marks or 'visible' in marks):
                finish = received + (2 if footprint else 0)
    visibility = 'visible' if 'visible' in marks else 'hidden'
    paths = [s for s in ('fast', 'fallback', 'full') if s in marks]
    if len(paths) != 1:
        raise RuntimeError(f'Missing or ambiguous path marker: {marks}')
    row = [paths[0], visibility]
    if footprint:
        if size <= 0:
            raise RuntimeError('Invalid final physical footprint')
        return row + [count, round(peak, 2), round(peak_ms, 2), round(size, 2)]
    return row + [round(1000 * (marks[s] - start), 2) for s in STAGES]


def measure(binary, sample, variant, timeout, footprint):
    env = dict(os.environ, JUSTMD_PROBE='1', JUSTMD_C3=str(int(variant == 'C3')))
    env.pop('JUSTMD_SCROLL_CHECK', None)
    env.pop('JUSTMD_FULL_LAYOUT', None)
    start = perf_counter()
    with subprocess.Popen([binary, sample], env=env, stdout=subprocess.DEVNULL,
                          stderr=subprocess.PIPE, bufsize=0) as child:
        try:
            return collect(child, start, timeout, footprint)
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
            sleep(.25)


def idle(binary, sample, timeout):
    # Separate from the single-process peak tests. Both readers are idle together.
    usage = usage_reader()
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['variant', 'elapsed_s', 'visibility', 'footprint_MiB', 'cpu_ms'])
    with ExitStack() as stack:
        readers = {}
        for variant in ('C2', 'C3'):
            env = dict(os.environ, JUSTMD_PROBE='1', JUSTMD_C3=str(int(variant == 'C3')))
            start = perf_counter()
            child = stack.enter_context(subprocess.Popen(
                [binary, sample], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, bufsize=0))
            stack.callback(child.terminate)
            visibility = collect(child, start, timeout, None)[1]
            readers[variant] = child, visibility
        sleep(2)
        start = perf_counter()
        cpu = {}
        for second in range(61):
            sleep(max(0, start + second - perf_counter()))
            for variant, (child, visibility) in readers.items():
                sample_usage = usage(child.pid)
                total = sample_usage.user + sample_usage.system
                writer.writerow([variant, round(perf_counter()-start, 3), visibility,
                                 round(sample_usage.phys_footprint / 2**20, 2),
                                 round((total-cpu.setdefault(variant, total))/1e6, 3)])
            sys.stdout.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('directory', type=Path)
    parser.add_argument('runs', type=int)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--memory', action='store_true')
    mode.add_argument('--idle', action='store_true', help='One simultaneous 60 s check on 100 MiB')
    parser.add_argument('--timeout', type=float, default=60)
    parser.add_argument('--samples', nargs='+', default=SAMPLES)
    args = parser.parse_args()
    if args.runs < 1 or args.timeout <= 0:
        parser.error('runs and timeout must be positive')
    for flag in ('JUSTMD_CHECK', 'JUSTMD_SCROLL_CHECK'):
        os.environ.pop(flag, None)
    if args.idle:
        return idle(args.binary.resolve(), args.directory.resolve() / 'probe-100m.md', args.timeout)
    footprint = None
    if args.memory:
        usage = usage_reader()
        def footprint(pid):
            return usage(pid).phys_footprint / 2**20
    columns = (['samples', 'peak_MiB', 'peak_ms', 'after_2s_MiB'] if footprint
               else [s + '_ms' for s in STAGES])
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['sample', 'variant', 'run', 'path', 'visibility', *columns])
    for name in args.samples:
        sample = args.directory.resolve() / f'probe-{name}.md'
        if not sample.is_file():
            parser.error(f'Missing {sample}')
        rows = {'C2': [], 'C3': []}
        for run in range(args.runs + 1):
            for variant in (('C3', 'C2') if run % 2 else ('C2', 'C3')):
                result = measure(args.binary.resolve(), sample, variant, args.timeout, footprint)
                writer.writerow([name, variant, run, *result])
                sys.stdout.flush()
                if run:
                    rows[variant].append(result[2:])
        for variant, values in rows.items():
            fields = []
            for column, numbers in zip(columns, zip(*values)):
                p95 = sorted(numbers)[ceil(.95 * len(numbers)) - 1]
                fields.append(f'{column}={median(numbers):.2f}/{p95:.2f}')
            print(name, variant, 'median/p95', *fields, file=sys.stderr, flush=True)


if __name__ == '__main__':
    main()
