"""Compare native C2 and C3 output, including fast and fallback documents."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import re
import selectors
import subprocess
import sys
import time


def fixtures():
    # Keep the first four byte-for-byte identical to windows/c3check.py.
    head = "# 文档测试 · JustMD 🧭\n\n"
    yield "refs", "fallback", (
        head
        + "[跳到远处][id] 和 **加粗内容**。脚注[^1]\n\n"
        + "正文与 *强调*。\n\n" * 15000
        + "[id]: /target\n\n[^1]: 跨段脚注内容\n"
    )
    yield "guard", "fallback", head + "##   ###\n\n换行&NewLine;检查\n\n"
    yield "varied", "fast", (
        head
        + "".join(
            f"第{i}段 **中文** 与 *English* 🧭，内容编号 {i*751}。\n\n"
            for i in range(24000)
        )
        + "## END 24000\n"
    )
    yield "rich", "fallback", (
        head
        + "".join(
            f"## Section {i}\n\n> 说明文字 **编号 {i}**。\n\n- One\n- Two\n\n~~~rust\nlet i={i};\n~~~\n\n"
            for i in range(100000)
        )
        + "## END\n"
    )

    # A CRLF document with the 128 KiB cutoff halfway through a UTF-8 scalar.
    para = "中文 **bold** 与 *italic*。\r\n\r\n"
    prefix = "## 同名标题\r\n\r\n"
    prefix += para * ((128 * 1024 - len(prefix.encode()) - 3) // len(para.encode()))
    prefix += "x" * (128 * 1024 - len(prefix.encode()) - 2)
    yield "boundary", "fast", (
        prefix + "🧭批次末尾\r\n\r\n## 同名标题\r\n\r\n"
        + "".join(f"分批后第 {i} 段 e\u0301 🧩\r\n\r\n" for i in range(100))
    )


def run(binary, path, c3, expected):
    env = dict(os.environ, JUSTMD_PROBE="1", JUSTMD_CHECK="1", JUSTMD_C3=str(int(c3)))
    start = time.perf_counter()
    deadline = start + 90
    ready_ms = None
    log = bytearray()
    with subprocess.Popen([binary, path], env=env, stdout=subprocess.DEVNULL,
                          stderr=subprocess.PIPE) as child:
        try:
            with selectors.DefaultSelector() as poll:
                poll.register(child.stderr, selectors.EVENT_READ)
                while poll.select(max(0, deadline - time.perf_counter())):
                    part = os.read(child.stderr.fileno(), 8192)
                    if not part:
                        break
                    log.extend(part)
                    if ready_ms is None and b"PROBE ready\n" in log:
                        ready_ms = round((time.perf_counter() - start) * 1000, 2)
                else:
                    raise TimeoutError(f"{path.name} ({expected})")
            status = child.wait(timeout=max(0, deadline - time.perf_counter()))
        finally:
            if child.poll() is None:
                child.kill()

    trace = log.decode(errors="replace")
    modes = re.findall(r"^PROBE (fast|fallback|full)$", trace, re.M)
    results = re.findall(r"^CHECK ([\da-fA-F]{64}) ([1-9]\d*) (\S+)$", trace, re.M)
    if status or modes != [expected] or ready_ms is None or len(results) != 1:
        raise RuntimeError(f"{path.name} expected {expected}, exit {status}\n{trace[-2000:]}")
    return ready_ms, results[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("new_sample_dir", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    root = args.new_sample_dir.resolve()
    root.mkdir(parents=True, exist_ok=False)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["sample", "bytes", "source_sha256", "c3_path", "c2_ready_ms",
                     "c3_ready_ms", "output_sha256", "utf16_length", "view_hashes", "result"])
    for name, mode, text in fixtures():
        path = root / f"probe-{name}.md"
        data = text.encode("utf-8")
        path.write_bytes(data)
        t2, baseline = run(binary, path, False, "full")
        if path.read_bytes() != data:
            raise RuntimeError(f"C2 changed {path}")
        t3, candidate = run(binary, path, True, mode)
        if path.read_bytes() != data:
            raise RuntimeError(f"C3 changed {path}")
        if baseline != candidate:
            raise RuntimeError(f"{name} mismatch\nC2: {baseline}\nC3: {candidate}")
        writer.writerow([name, len(data), hashlib.sha256(data).hexdigest(), mode,
                         t2, t3, *candidate, "PASS"])
        sys.stdout.flush()


if __name__ == "__main__":
    main()
