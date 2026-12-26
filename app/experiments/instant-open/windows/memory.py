"""Standalone memory sampling, separate from timing to avoid observer cost."""

import bench
from bench import *
from idle import group, snapshot


def observe(v, s, writer):
    path = root / "samples" / ("probe-" + s + ".md")
    args = [str(root / (v + ".exe"))] + ([str(path)] if s != "empty" else [])
    start_time = time.perf_counter()
    p = subprocess.Popen(args)
    w = None
    try:
        while True:
            now = time.perf_counter() - start_time
            if not w:
                w = window(p.pid)
            procs = group(p.pid)
            mem = snapshot(procs)
            writer.writerow([v, s, round(now * 1000, 2), len(procs), *mem])
            if w and now > (7 if s == "100m" else 1.6):
                break
            if now > 30:
                raise TimeoutError(v)
            time.sleep(0.04)
        if s != "empty":
            assert path.name in g.GetWindowText(w)
        if s == "empty":
            g.SetWindowPos(
                w,
                k.HWND_TOPMOST,
                0,
                0,
                0,
                0,
                k.SWP_NOMOVE | k.SWP_NOSIZE | k.SWP_NOACTIVATE,
            )
            time.sleep(0.2)
            save(capture(w), v + "-empty")
    finally:
        if w:
            stop(p, w)
        elif p.poll() is None:
            p.terminate()
    print(v, s, len(procs), flush=True)


if __name__ == "__main__":
    with mss.MSS() as bench.screen, (root / "memory.csv").open("x", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(
            "variant sample ms processes uss_MiB cpu_sec switches handles threads".split()
        )
        for s in ["100m", "baseline", "empty"]:
            for v in ["A", "B", "C1", "C2"]:
                observe(v, s, writer)
                out.flush()
