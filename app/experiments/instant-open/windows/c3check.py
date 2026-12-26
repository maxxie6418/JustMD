"""Visual parity and early navigation, using synthetic fixtures only."""

from paired import *


def create():
    head = "# 文档测试 · JustMD 🧭\n\n"
    refs = (
        head
        + "[跳到远处][id] 和 **加粗内容**。脚注[^1]\n\n"
        + ("正文与 *强调*。\n\n" * 15000)
        + "[id]: /target\n\n[^1]: 跨段脚注内容\n"
    )
    text = (
        head
        + "".join(
            f"第{i}段 **中文** 与 *English* 🧭，内容编号 {i*751}。\n\n"
            for i in range(24000)
        )
        + "## END 24000\n"
    )
    rich = (
        head
        + "".join(
            f"## Section {i}\n\n> 说明文字 **编号 {i}**。\n\n- One\n- Two\n\n~~~rust\nlet i={i};\n~~~\n\n"
            for i in range(100000)
        )
        + "## END\n"
    )
    for name, src in [
        ("refs", refs),
        ("varied", text),
        ("rich", rich),
        ("guard", head + "##   ###\n\n换行&NewLine;检查\n\n"),
    ]:
        (root / "samples" / f"probe-{name}.md").write_text(
            src, encoding="utf8", newline="\n"
        )


def fixture(v, s):
    p, w, tr, t = b.start(v, s)
    try:
        data = wait_ready(v, tr, t)
        time.sleep(0.4)
        shots = []
        for key in [None, k.VK_END, k.VK_HOME]:
            if key:
                g.PostMessage(w, k.WM_KEYDOWN, key, 0)
                time.sleep(0.3)
            pic = b.capture(w)
            shots.append(pic[:, 8:-8])
        assert np.array_equal(shots[0], shots[-1])
        if s == "varied":
            # Beyond the 128 KiB prefix. Both readers must land on the same text.
            for _ in range(180):
                g.PostMessage(w, k.WM_KEYDOWN, k.VK_NEXT, 0)
            time.sleep(1.0)
            middle = b.capture(w)[:, 8:-8]
            assert not np.array_equal(middle, shots[0])
            shots.append(middle)
            if v == "C3":
                b.save(middle, "round2/varied-middle")
        if v == "C3":
            assert ("segmented" in data) == (s == "varied")
            b.save(shots[0], f"round2/{s}-first")
            b.save(shots[1], f"round2/{s}-last")
        return shots, data["ready"]
    finally:
        b.stop(p, w)


def early():
    p, w, tr, t = b.start("C3", "100m")
    try:
        assert "ready" not in trace(tr, t)
        g.PostMessage(w, k.WM_KEYDOWN, k.VK_END, 0)
        data = wait_ready("C3", tr, t)
        time.sleep(0.35)
        assert np.array_equal(
            b.capture(w)[:, 8:-8, ::-1],
            np.asarray(Image.open(out / "100m-end.png"))[:, 8:-8],
        )
        print("PASS queued End before ready", data["ready"])
    finally:
        b.stop(p, w)
    p, w, tr, t = b.start("C3", "100m")
    assert "ready" not in trace(tr, t)
    b.stop(p, w)
    print("PASS close during indexing", p.returncode)


def watcher():
    path = root / "samples/probe-watch.md"
    path.write_bytes((root / "samples/probe-varied.md").read_bytes())
    p, w, tr, t = b.start("C3", "watch")
    try:
        wait_ready("C3", tr, t)
        with path.open("ab") as f:
            f.write(b"\n\nChanged\n")
        time.sleep(0.6)
        assert "文件有变化" in g.GetWindowText(w)
        print("PASS external change notification")
    finally:
        b.stop(p, w)


if __name__ == "__main__":
    create()
    with mss.MSS() as b.screen:
        for s in ["refs", "guard", "varied", "rich"]:
            path = root / "samples" / f"probe-{s}.md"
            before = sha(path)
            a, ta = fixture("C2", s)
            c, tc = fixture("C3", s)
            assert sha(path) == before
            assert all(np.array_equal(x, y) for x, y in zip(a, c)), s
            print("PASS", s, path.stat().st_size, ta, tc, flush=True)
        early()
        watcher()
    # Time the fallback separately, with no sampling during latency trials.
    with (out / "rich.csv").open("x", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(["variant", "run", "ready", "layout", "after_MiB"])
        for i in range(1, 5):
            for v in (["C2", "C3"] if i % 2 else ["C3", "C2"]):
                p, w, tr, t = b.start(v, "rich")
                try:
                    data = wait_ready(v, tr, t)
                    time.sleep(0.25)
                    data.update(trace(tr, t))
                    if v == "C3":
                        assert "fallback" in data
                    mem = psutil.Process(p.pid).memory_full_info().uss / 1048576
                    writer.writerow(
                        [v, i, data["ready"], data["layout"], round(mem, 2)]
                    )
                    f.flush()
                finally:
                    b.stop(p, w)
