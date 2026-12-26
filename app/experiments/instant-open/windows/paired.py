"""Fresh-process paired trials. The C2 control remains byte-for-byte unchanged."""

import csv, time, sys, hashlib
import bench as b
from compare import mask, elapsed
from bench import root, g, k, np, psutil, mss, Image

out = root / "round2"
out.mkdir(exist_ok=True)
control = "3ee8ece3d0c08af1cf8f11f88d4465f2534fd9f9e11dd9f275a7f442ed9a337d"


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def trace(path, t):
    return {
        key: round((int(stamp) - t) / 1000, 2)
        for key, stamp in (
            line.split()
            for line in path.read_text().splitlines()
            if len(line.split()) == 2
        )
    }


def wait_ready(v, tr, t):
    while elapsed(t) < 30000:
        data = trace(tr, t)
        if v == "C2" and "response" in data:
            data["ready"] = data["response"]
        if "ready" in data:
            return data
        time.sleep(0.01)
    raise TimeoutError(data)


def run(v, s, i, ref):
    p, w, tr, t = b.start(v, s)
    try:
        assert (root / "C2.exe").is_file()
        proc = psutil.Process(p.pid)
        x, y, X, Y = b.rect(w)
        assert (X - x, Y - y) == (1000, 700)

        def shot():
            x, y, X, Y = b.rect(w)
            return mask(np.asarray(b.screen.grab((x, y, x + 590, y + 250))))

        while elapsed(t) < 20000:
            pic = shot()
            if (
                2 * (pic & ref).sum() / (pic.sum() + ref.sum()) > 0.80
                and "layout " in tr.read_text()
            ):
                visible = elapsed(t)
                break
        else:
            raise TimeoutError("visible")
        b.wheel(w)
        while elapsed(t) - visible < 2000:
            pic = shot()
            if (pic & ref).sum() / ref.sum() < 0.35 and 400 < pic.sum() < 12000:
                scroll = elapsed(t)
                break
        else:
            raise TimeoutError("scroll")
        data = wait_ready(v, tr, t)
        if v == "C3":
            assert "segmented" in data
        time.sleep(0.12)
        ready_mem = proc.memory_full_info().uss / 1048576
        g.PostMessage(w, k.WM_KEYDOWN, k.VK_END, 0)
        time.sleep(0.16)
        end = b.capture(w)
        target = out / f"{s}-end.png"
        if not target.exists():
            assert v == "C2"
            b.save(end, "round2/" + s + "-end")
        same = np.array_equal(
            end[:, 8:-8, ::-1], np.asarray(Image.open(target))[:, 8:-8]
        )
        if not same:
            b.save(end, f"round2/{v}-{s}-{i}-different")
        g.PostMessage(w, k.WM_KEYDOWN, k.VK_HOME, 0)
        time.sleep(0.13)
        home = b.capture(w)
        top = np.array_equal(
            home[:, 8:-8, ::-1], np.asarray(Image.open(root / "C2.png"))[:, 8:-8]
        )
        if not top:
            b.save(home, f"round2/{v}-{s}-{i}-top")
        final_mem = proc.memory_full_info().uss / 1048576
    finally:
        start = time.perf_counter()
        b.stop(p, w)
        close = round(1000 * (time.perf_counter() - start), 2)
    return [
        s,
        v,
        i,
        data["response"],
        data["layout"],
        visible,
        scroll,
        data["ready"],
        round(ready_mem, 2),
        round(final_mem, 2),
        int(same),
        int(top),
        close,
    ]


if __name__ == "__main__":
    assert sha(root / "C2.exe") == control
    ref = mask(np.asarray(Image.open(root / "C2.png")))
    with mss.MSS() as b.screen, (out / (sys.argv[1] + ".csv")).open(
        "x", newline=""
    ) as f:
        wr = csv.writer(f)
        wr.writerow(
            "sample variant run response layout visible scroll ready ready_MiB return_MiB end_ok home_ok exit".split()
        )
        for s in sys.argv[3:]:
            path = root / "samples" / f"probe-{s}.md"
            before = sha(path)
            for i in range(1 + int(sys.argv[2])):
                for v in (["C2", "C3"] if i % 2 == 0 else ["C3", "C2"]):
                    for attempt in range(3):
                        try:
                            row = run(v, s, i, ref)
                            break
                        except (TimeoutError, ValueError, AssertionError) as exc:
                            print("RETRY", v, s, i, repr(exc), flush=True)
                            if attempt == 2:
                                raise
                            time.sleep(0.5)
                    print(row, flush=True)
                    wr.writerow(row)
                    f.flush()
            assert sha(path) == before
