"""Measure working set independently of the latency test, including pre-window work."""

from paired import root, out, sha, control, trace, wait_ready, b, psutil, time, csv
import subprocess, os


def trial(v, s, i, samples, summary):
    tr = out / (v + ".trace")
    tr.write_text("")
    t = time.time_ns() // 1000
    p = subprocess.Popen(
        [root / (v + ".exe"), root / "samples" / f"probe-{s}.md"],
        env=dict(os.environ, JUSTMD_TRACE=str(tr)),
    )
    proc = psutil.Process(p.pid)
    peak = 0
    last = 0
    count = 0
    ready = None
    dwell = 60 if i == 0 else 1
    w = None
    try:
        while True:
            uss = proc.memory_full_info().uss / 1048576
            ms = round((time.time_ns() // 1000 - t) / 1000, 2)
            samples.writerow([s, v, i, ms, round(uss, 3)])
            if uss > peak:
                peak, at = uss, ms
            count += 1
            if ready is None:
                data = trace(tr, t)
                if "frame" in data and (v == "C2" or "ready" in data):
                    ready = max(data.get("ready", data["response"]), data["frame"])
                    w = b.window(p.pid)
                elif ms > 30000:
                    raise TimeoutError(v)
            if ready is not None and ms - ready >= dwell * 1000:
                break
            time.sleep(0.005 if ready is None or ms - ready < 900 else 0.5)
        assert w and not proc.children()
        row = [s, v, i, count, round(peak, 2), at, round(uss, 2), dwell, round(ms, 2)]
        summary.writerow(row)
        print(row, flush=True)
    finally:
        w = w or b.window(p.pid)
        if w:
            b.stop(p, w)
        elif p.poll() is None:
            p.terminate()


if __name__ == "__main__":
    assert sha(root / "C2.exe") == control
    with (out / "samples.csv").open("x", newline="") as f, (out / "memory.csv").open(
        "x", newline=""
    ) as g:
        samples, summary = csv.writer(f), csv.writer(g)
        samples.writerow("sample variant run ms USS_MiB".split())
        summary.writerow(
            "sample variant run samples peak_MiB peak_ms last_MiB dwell_sec last_ms".split()
        )
        for s in ["100m", "10m"]:
            for i in range(1, 7):
                for v in (["C2", "C3"] if i % 2 else ["C3", "C2"]):
                    trial(v, s, i, samples, summary)
                    f.flush()
                    g.flush()
        for v in ["C2", "C3"]:
            trial(v, "100m", 0, samples, summary)
            f.flush()
            g.flush()
