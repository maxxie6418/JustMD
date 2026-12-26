import bench
from bench import *
import win32pdh as pd
from contextlib import ExitStack


def group(pid):
    parent = psutil.Process(pid)
    return [parent] + parent.children(recursive=True)


def snapshot(procs):
    data = np.zeros(5)
    for proc in procs:
        try:
            c = proc.cpu_times()
            data += [
                proc.memory_full_info().uss / 1048576,
                c.user + c.system,
                proc.num_ctx_switches().voluntary,
                proc.num_handles(),
                proc.num_threads(),
            ]
        except psutil.Error:
            pass
    return data


def counters(procs):
    ids = {str(p.pid) for p in procs}
    query = pd.OpenQuery()
    stats = []
    for engine in set(
        pd.EnumObjectItems(None, None, "GPU Engine", pd.PERF_DETAIL_WIZARD)[1]
    ):
        if engine.startswith("pid_") and engine.split("_")[1] in ids:
            path = pd.MakeCounterPath(
                (None, "GPU Engine", engine, None, -1, "Utilization Percentage")
            )
            stats.append(pd.AddCounter(query, path))
    if stats:
        pd.CollectQueryData(query)
    return query, stats


def gpu(pair):
    query, stats = pair
    if not stats:
        return ""
    pd.CollectQueryData(query)
    total = 0
    for counter in stats:
        try:
            total += pd.GetFormattedCounterValue(counter, pd.PDH_FMT_DOUBLE)[1]
        except pd.error:
            pass
    return total


def idle(s):
    with ExitStack() as stack, (root / f"idle-{s}.csv").open("x", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(
            "variant second uss_MiB cpu_sec switches handles threads gpu_sum_percent engines".split()
        )
        entries = {}
        for i, v in enumerate(["A", "B", "C1", "C2"]):
            p, w, tr, t = start(v, s)
            stack.callback(stop, p, w)
            time.sleep(1)
            rc = g.GetWindowRect(w)
            stack.callback(
                g.SetWindowPos,
                w,
                k.HWND_NOTOPMOST,
                rc[0],
                rc[1],
                0,
                0,
                k.SWP_NOSIZE | k.SWP_NOACTIVATE,
            )
            g.SetWindowPos(
                w,
                k.HWND_NOTOPMOST,
                20 + (i % 2) * 1200,
                (i // 2) * 700,
                0,
                0,
                k.SWP_NOSIZE | k.SWP_NOACTIVATE,
            )
            procs = group(p.pid)
            pair = counters(procs)
            stack.callback(pd.CloseQuery, pair[0])
            entries[v] = procs, pair
        start_time = time.perf_counter()
        for sec in range(61):
            time.sleep(max(0, start_time + sec - time.perf_counter()))
            for v, (procs, pair) in entries.items():
                writer.writerow([v, sec, *snapshot(procs), gpu(pair), len(pair[1])])
            out.flush()
        for v, (procs, _) in entries.items():
            print(v, [p.pid for p in procs], flush=True)
    for sec in [5, 30]:
        time.sleep(5 if sec == 5 else 25)
        for v, (procs, _) in entries.items():
            print(s, v, sec, [p.pid for p in procs if p.is_running()], flush=True)


if __name__ == "__main__":
    for s in sys.argv[1:]:
        idle(s)
