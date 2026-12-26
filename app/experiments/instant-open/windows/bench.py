import site, os, sys, time, subprocess, ctypes, hashlib, csv
from pathlib import Path

root = Path(__file__).resolve().parents[3] / "target/winlab"
site.addsitedir(str(root / "python"))
import win32gui as g, win32process as wp, win32api as api, win32con as k
import psutil, mss, numpy as np
from PIL import Image

ctypes.windll.user32.SetProcessDpiAwarenessContext(-4)


def window(pid):
    found = []

    def visit(w, _):
        if (
            g.IsWindowVisible(w)
            and wp.GetWindowThreadProcessId(w)[1] == pid
            and g.GetClientRect(w)[2] > 300
        ):
            found.append(w)

    g.EnumWindows(visit, None)
    return found[0] if found else None


def rect(w):
    x, y = g.ClientToScreen(w, (0, 0))
    return (x, y, *g.ClientToScreen(w, g.GetClientRect(w)[2:]))


def capture(w):
    x, y, X, Y = rect(w)
    if not all(
        g.GetAncestor(g.WindowFromPoint(pt), 2) == w
        for pt in [(x + 60, y + 60), (X - 60, Y - 60), (x + 200, y + 180)]
    ):
        raise ValueError("covered")
    return np.array(screen.grab((x, y, X, Y)))[:, :, 0:3].copy()


def save(a, name):
    Image.fromarray(a[:, :, ::-1]).save(root / (name + ".png"))


def start(v, s):
    path = root / "samples" / ("probe-" + s + ".md")
    trace = root / (v + ".trace")
    trace.write_text("")
    args = [str(root / (v + ".exe"))] + ([str(path)] if s != "empty" else [])
    env = dict(os.environ, JUSTMD_TRACE=str(trace))
    t = time.time_ns() // 1000
    p = subprocess.Popen(args, env=env)
    try:
        while time.time_ns() // 1000 - t < 30000000 and p.poll() is None:
            w = window(p.pid)
            if w:
                g.SetWindowPos(
                    w,
                    k.HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    k.SWP_NOMOVE | k.SWP_NOSIZE | k.SWP_NOACTIVATE,
                )
                return p, w, trace, t
            time.sleep(0.002)
        raise RuntimeError((v, p.poll(), trace.read_text()))
    except:
        if p.poll() is None:
            p.terminate()
        raise


def stop(p, w):
    g.PostMessage(w, k.WM_CLOSE, 0, 0)
    try:
        p.wait(10)
    except subprocess.TimeoutExpired:
        if g.IsWindow(w) and wp.GetWindowThreadProcessId(w)[1] == p.pid:
            g.PostMessage(w, k.WM_CLOSE, 0, 0)
            p.wait(10)
        raise


def wheel(w):
    x, y, X, Y = rect(w)
    dest = g.WindowFromPoint(((x + X) // 2, (y + Y) // 2))
    assert g.GetAncestor(dest, 2) == w
    g.PostMessage(
        dest,
        k.WM_MOUSEWHEEL,
        (-120 << 16) & 0xFFFFFFFF,
        api.MAKELONG((x + X) // 2, (y + Y) // 2),
    )


def smoke(v):
    p, w, trace, t = start(v, "baseline")
    try:
        time.sleep(1.2)
        print(v, rect(w), g.GetWindowText(w), trace.read_text(), flush=True)
        a = capture(w)
        save(a, v)
        wheel(w)
        time.sleep(0.35)
        b = capture(w)
        print("changed", np.mean(a != b), flush=True)
        save(b, v + "-scroll")
    finally:
        stop(p, w)


if __name__ == "__main__":
    with mss.MSS() as screen:
        for v in sys.argv[1:]:
            smoke(v)
