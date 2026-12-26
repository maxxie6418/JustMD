from bench import *
import bench

variants = ["A", "B", "C1", "C2"]


def elapsed(t):
    return round((time.time_ns() // 1000 - t) / 1000, 2)


def mask(img):
    return img[42:240, 150:580, 1] < 180


def measure(v, s, i):
    ref = mask(np.asarray(Image.open(root / (v + ".png"))))
    p, w, tr, t = start(v, s)
    row = dict(sample=s, variant=v, run=i, window=elapsed(t))
    try:
        x, y, X, Y = rect(w)
        if (X - x, Y - y) != (1000, 700):
            raise ValueError(rect(w))

        def shot():
            x, y, X, Y = rect(w)
            return mask(np.asarray(bench.screen.grab((x, y, x + 590, y + 250))))

        while elapsed(t) - row["window"] < 9000:
            img = shot()
            score = 2 * (img & ref).sum() / (img.sum() + ref.sum())
            if score > 0.80 and "layout " in tr.read_text():
                row["visible"] = elapsed(t)
                break
        else:
            raise ValueError((v, s, score, tr.read_text()))
        if s != "1k":
            wheel(w)
            while elapsed(t) - row["visible"] < 2000:
                img = shot()
                if (img & ref).sum() / ref.sum() < 0.35 and 400 < img.sum() < 12000:
                    row["scroll"] = elapsed(t)
                    break
        time.sleep(0.06)
        procs = [psutil.Process(p.pid)]
        procs += procs[0].children(recursive=True)
        for j, proc in enumerate(procs):
            try:
                mem = proc.memory_full_info().uss / 1048576
                row["group"] = round(row.get("group", 0) + mem, 2)
                if not j:
                    row["main_mem"] = round(mem, 2)
            except psutil.Error:
                pass
        row["n"] = len(procs)
        for line in tr.read_text().splitlines():
            key, stamp = line.split()
            row[key] = round((int(stamp) - t) / 1000, 2)
    finally:
        before = time.perf_counter()
        stop(p, w)
        row["exit"] = round((time.perf_counter() - before) * 1000, 2)
    gone = psutil.wait_procs(procs, timeout=2)[1]
    row["remaining"] = len(gone)
    return row


if __name__ == "__main__":
    small = root / "samples/probe-1k.md"
    small.write_bytes(
        (root / "samples/probe-baseline.md")
        .read_bytes()[:1024]
        .decode("utf8", "ignore")
        .encode()
        .ljust(1024)
    )
    with mss.MSS() as bench.screen, (root / (sys.argv[1] + ".csv")).open(
        "x", newline=""
    ) as out:
        writer = csv.DictWriter(
            out,
            "sample variant run main setup request response layout frame settled window visible scroll main_mem group n exit remaining".split(),
            extrasaction="ignore",
        )
        writer.writeheader()
        for s in sys.argv[3:]:
            sha = lambda: hashlib.sha256(
                (root / f"samples/probe-{s}.md").read_bytes()
            ).hexdigest()
            a = sha()
            for i in range(int(sys.argv[2]) + 1):
                k0 = i % 4
                for v in variants[k0:] + variants[:k0]:
                    try:
                        row = measure(v, s, i)
                    except Exception as e:
                        print(v, s, i, repr(e), flush=True)
                        with (root / (sys.argv[1] + "-failures.csv")).open(
                            "a", newline=""
                        ) as f:
                            csv.writer(f).writerow(
                                [
                                    v,
                                    s,
                                    i,
                                    type(e).__name__,
                                    (root / (v + ".trace")).read_text(),
                                ]
                            )
                        continue
                    writer.writerow(row)
                    out.flush()
                    print(row, flush=True)
            assert sha() == a
