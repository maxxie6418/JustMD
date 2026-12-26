"""Time rendering the empty start page. No inference about input readiness."""

import bench
from bench import *
from compare import elapsed, variants


def run(v):
    a = np.asarray(Image.open(root / (v + "-empty.png")))
    x0, y0, x1, y1 = (150, 50, 645, 118) if v.startswith("C") else (250, 150, 750, 550)
    ref = a[y0:y1, x0:x1, 1] < 180
    assert ref.sum() > 100
    p, w, tr, t = start(v, "empty")
    try:
        x, y, X, Y = rect(w)
        while elapsed(t) < 5000:
            img = (
                np.asarray(bench.screen.grab((x + x0, y + y0, x + x1, y + y1)))[:, :, 1]
                < 180
            )
            if 2 * (img & ref).sum() / (img.sum() + ref.sum()) > 0.84:
                result = elapsed(t)
                time.sleep(0.15)
                return result
        raise TimeoutError(v)
    finally:
        stop(p, w)


if __name__ == "__main__":
    with mss.MSS() as bench.screen, (root / "empty.csv").open("x", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["variant", "run", "visible"])
        for i in range(21):
            for v in variants[i % 4 :] + variants[: i % 4]:
                row = [v, i, run(v)]
                writer.writerow(row)
                out.flush()
                print(row, flush=True)
