"""Validate the samples and build a compact, reproducible results table."""

import csv
import statistics as st
from pathlib import Path
from summarize import summarize, pct, root
import hashlib


def read(name):
    with (root / (name + ".csv")).open() as f:
        return list(csv.DictReader(f))


def table(header, rows):
    print("| " + " | ".join(header) + " |")
    print("|" + "---|" * len(header))
    for row in rows:
        print("| " + " | ".join(map(str, row)) + " |")
    print()


def pair(row, key):
    return (
        " / ".join(f'{float(row[key+"_"+p]):.0f}' for p in ["median", "p95"])
        if row[key + "_median"]
        else "—"
    )


variants = ["A", "B", "C1", "C2"]
samples = {
    "baseline": "100 KiB",
    "1m": "1 MiB",
    "1k": "1 KiB",
    "10m": "10 MiB",
    "100m": "100 MiB",
}


def desktop():
    data = read("summary")
    assert len(data) == 20
    for r in data:
        assert int(r["runs"]) >= 20, r
        assert r["scroll_ok"] == r["runs"] or r["sample"] == "1k", r
    print("### 新进程打开\n\n单位 ms，表内为中位数 / P95。可见和滚动均包含启动时间。\n")
    table(
        [
            "文件",
            "版本",
            "有效轮数",
            "排版",
            "正文可见",
            "滚动生效",
            "关闭至主进程退出",
            "2 秒残留数",
        ],
        (
            [
                samples[r["sample"]],
                r["variant"],
                r["runs"],
                *[pair(r, k) for k in ("layout", "visible", "scroll", "exit")],
                r["remaining"],
            ]
            for r in data
        ),
    )
    print("### 同位置复核\n")
    rows = []
    for v in ["A", "B"]:
        group = [r for r in read("control") if r["variant"] == v and int(r["run"])]
        assert len(group) == 20
        rows.append(
            [
                v,
                len(group),
                *[
                    round(st.median(float(r[k]) for r in group))
                    for k in ("visible", "scroll")
                ],
            ]
        )
    table(["版本", "轮数", "可见中位数 ms", "滚动中位数 ms"], rows)


def resource():
    print(
        "### 资源\n\n内存按进程组 USS 计，单位 MiB。CPU 是单逻辑核百分比。GPU 为能归属的引擎利用率之和的时间均值，空缺表示未取得计数器。\n"
    )
    rows = []
    for s in ["empty", "baseline"]:
        for v in variants:
            group = [r for r in read("idle-" + s) if r["variant"] == v]
            assert len(group) == 61
            delta = lambda name: float(group[-1][name]) - float(group[0][name])
            gpu = [
                float(r["gpu_sum_percent"]) for r in group[1:] if r["gpu_sum_percent"]
            ]
            rows.append(
                [
                    samples.get(s, "空窗"),
                    v,
                    round(float(group[-1]["uss_MiB"]), 1),
                    round(delta("cpu_sec") / 60 * 100, 3),

                    round(st.mean(gpu), 3) if gpu else "—",
                    int(float(group[-1]["handles"])),
                ]
            )
    table(["文件", "版本", "60 秒内存", "CPU %", "GPU %", "句柄"], rows)
    mem = read("memory")
    table(
        ["采样峰值", "A", "B", "C1", "C2"],
        (
            [
                samples.get(s, "空窗"),
                *[
                    round(
                        max(
                            float(r["uss_MiB"])
                            for r in mem
                            if r["variant"] == v and r["sample"] == s
                        ),
                        1,
                    )
                    for v in variants
                ],
            ]
            for s in ["empty", "baseline", "100m"]
        ),
    )


def core():
    print(
        "### Rust 核心\n\n单进程内每个样本预热后 20 次，单位 ms。各阶段独立取中位数。\n"
    )
    data = read("core")
    rows = []
    for n in sorted({int(r["bytes"]) for r in data}):
        group = [r for r in data if int(r["bytes"]) == n]
        assert len(group) == 20
        rows.append(
            [
                n,
                *[
                    round(st.median(int(r[k]) for r in group) / 1000, 3)
                    for k in (
                        "read_hash_us",
                        "decode_us",
                        "session_us",
                        "preview_us",
                        "total_us",
                    )
                ],
                round(pct([int(r["total_us"]) for r in group], 0.95) / 1000, 3),
            ]
        )
    table(["字节", "读取及哈希", "解码", "会话", "首块预览", "合计", "合计 P95"], rows)


if __name__ == "__main__":
    desktop()
    empty = read("empty")
    table(
        ["版本", "空窗内容可见中位数 ms", "P95 ms"],
        [
            [v, round(st.median(values), 2), pct(values, 0.95)]
            for v in variants
            for values in [
                [
                    float(r["visible"])
                    for r in empty
                    if r["variant"] == v and int(r["run"])
                ]
            ]
        ],
    )
    resource()
    core()
    print("### 样本与构建 SHA-256\n")
    table(
        ["文件", "SHA-256"],
        (
            [p.name, hashlib.sha256(p.read_bytes()).hexdigest()]
            for p in [
                *sorted((root / "samples").glob("probe-*.md")),
                *sorted(root.glob("*.exe")),
            ]
        ),
    )
