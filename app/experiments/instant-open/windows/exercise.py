from bench import *
import bench
from idle import group, snapshot


def samples():
    folder = root / "samples"
    article = "# JustMD Probe\n\n## 视口测试 · 中文与 English 🧭\n\n"
    article += "> 轻量阅读，**强调文本**、*斜体*与 `inline code`。\n\n1. 中文标点「测试」\n2. Emoji 🙂 🔎\n\n"
    article += '~~~rust\nfn main() { println!("hello"); }\n~~~\n\n'
    (folder / "probe-mixed.md").write_text(
        article
        + "".join(
            f"{i:06} — 第 {i} 段 · **Markdown** 测试内容，滚动验证。\n\n"
            for i in range(16000)
        )
        + "## END 16000\n",
        encoding="utf8",
    )
    (folder / "probe-long.md").write_text(
        article + "长行Abcd " * 20000 + "\n\n## END\n", encoding="utf8"
    )
    (folder / "probe-code.md").write_text(
        article + ("~~~js\nconsole.log(123);\n~~~\n\n" * 5000) + "## END\n",
        encoding="utf8",
    )


def exercise(v, s):
    path = root / "samples" / f"probe-{s}.md"
    sha = hashlib.sha256(path.read_bytes()).digest()
    p, w, tr, t = start(v, s)
    try:
        time.sleep(1.3)
        a = capture(w)
        save(a, v + "-" + s)
        x, y, X, Y = rect(w)
        procs = group(p.pid)
        before = snapshot(procs)

        # Sample a strip of the document, excluding the title bar and scrollbars.
        def strip():
            return np.asarray(bench.screen.grab((x + 165, y + 110, x + 525, y + 570)))[
                ::3, ::3, 1
            ].copy()

        previous = strip()
        start_time = time.perf_counter()
        stamps = []
        sent = 0
        blanks = 0
        while (now := time.perf_counter() - start_time) < 2.2:
            if sent < 80 and now >= sent * 0.025:
                wheel(w)
                sent += 1
            current = strip()
            if (current < 160).sum() < 10:
                blanks += 1
            if np.mean((current < 175) != (previous < 175)) > 0.005:
                stamps.append(round((time.perf_counter() - start_time) * 1000, 2))
                previous = current
        after = snapshot(procs)
        save(capture(w), v + "-down-" + s)
        if s == "mixed":
            rc = g.GetWindowRect(w)
            try:
                g.SetWindowPos(w, 0, 0, 0, 560, 590, k.SWP_NOMOVE | k.SWP_NOZORDER)
                time.sleep(0.35)
                save(capture(w), v + "-narrow")
            finally:
                g.SetWindowPos(
                    w,
                    0,
                    0,
                    0,
                    rc[2] - rc[0],
                    rc[3] - rc[1],
                    k.SWP_NOMOVE | k.SWP_NOZORDER,
                )
            time.sleep(0.2)
        if v.startswith("C"):
            for key, name in [(k.VK_END, "end"), (k.VK_HOME, "home")]:
                g.PostMessage(w, k.WM_KEYDOWN, key, 0)
                time.sleep(0.25)
                picture = capture(w)
                save(picture, v + "-" + name + "-" + s)
                assert np.array_equal(a, picture) == (name == "home")
            if s == "mixed":
                g.SendMessage(w, k.WM_LBUTTONDOWN, 1, api.MAKELONG(170, 54))
                g.SendMessage(w, k.WM_MOUSEMOVE, 1, api.MAKELONG(450, 170))
                g.SendMessage(w, k.WM_LBUTTONUP, 0, api.MAKELONG(450, 170))
                time.sleep(0.15)
                save(capture(w), v + "-selection")
        gaps = np.diff(stamps)
        return [
            v,
            s,
            sent,
            len(stamps),
            blanks,
            round(np.percentile(gaps, 95), 2) if len(gaps) else "",
            round(max(gaps), 2) if len(gaps) else "",
            before[0],
            after[0],
            *stamps,
        ]
    finally:
        stop(p, w)
        assert sha == hashlib.sha256(path.read_bytes()).digest()


if __name__ == "__main__":
    samples()
    with mss.MSS() as bench.screen, (root / "scroll.csv").open("x", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(
            "variant sample sent changes blank_samples p95_gap max_gap before_MiB after_MiB timestamps_ms".split()
        )
        for s in ["mixed", "long", "code"]:
            for v in ["A", "B", "C1", "C2"]:
                row = exercise(v, s)
                print(row[:9], flush=True)
                writer.writerow(row[:9] + [" ".join(map(str, row[9:]))])
                out.flush()
