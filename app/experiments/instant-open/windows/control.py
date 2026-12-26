"""Same-position control. Allow the first heading to translate during fade-in."""

import bench
from bench import *
from compare import elapsed
from contextlib import contextmanager


@contextmanager
def position():
    paths = [
        Path(os.environ["LOCALAPPDATA"]) / ("app.justmd.winlab." + v) / "window.json"
        for v in ["base", "fast"]
    ]
    originals = [f.read_bytes() for f in paths]
    try:
        for f in paths:
            f.write_bytes(originals[0])
        yield
    finally:
        for f, b in zip(paths, originals):
            f.write_bytes(b)


def observe(v, i):
    ref = np.array(Image.open(root / (v + ".png")))[60:222, 162:572, 1] < 180
    p, w, tr, t = start(v, "baseline")
    try:
        x, y, X, Y = rect(w)
        row = [v, i, x, y]
        samples = []
        while elapsed(t) < 3500:
            img = np.asarray(bench.screen.grab((x + 162, y + 60, x + 572, y + 225)))[
                :, :, 1
            ]
            now = elapsed(t)
            dark = img < 215
            area = dark.sum()
            if not 1000 < area < 18000:
                continue
            dice = max(
                2 * (dark[j : j + 162] & ref).sum() / (area + ref.sum())
                for j in range(4)
            )
            samples.append((now, round(dice, 3)))
            if dice > 0.68 and "layout " in tr.read_text():
                row.append(now)
                break
        if len(row) != 5:
            raise ValueError(samples[-3:])
        wheel(w)
        while elapsed(t) < 3000:
            img = (
                np.asarray(bench.screen.grab((x + 162, y + 60, x + 572, y + 222)))[
                    :, :, 1
                ]
                < 180
            )
            if 400 < img.sum() < 12000 and (img & ref).sum() / ref.sum() < 0.35:
                row.append(elapsed(t))
                break
        time.sleep(0.2)
        row.append(" ".join(f"{a}:{b}" for a, b in samples))
        return row
    finally:
        stop(p, w)


if __name__ == "__main__":
    with position(), mss.MSS() as bench.screen, (root / "control.csv").open(
        "x", newline=""
    ) as out:
        writer = csv.writer(out)
        writer.writerow("variant run x y visible scroll matches".split())
        for i in range(21):
            for v in ("AB" if i % 2 == 0 else "BA"):
                row = observe(v, i)
                writer.writerow(row)
                out.flush()
                print(row[:6], flush=True)
