import bench as b


def sample():
    for p in b.psutil.process_iter(["name"]):
        if p.info["name"] != "msedgewebview2.exe":
            continue
        try:
            args = p.cmdline()
            profile = next(
                (
                    a.split("app.justmd.winlab.")[1].split("\\")[0]
                    for a in args
                    if "app.justmd.winlab." in a
                ),
                "",
            )
            if profile not in ("base", "fast"):
                continue
            kind = next((a[7:] for a in args if a.startswith("--type=")), "browser")
            yield [
                profile,
                p.pid,
                p.ppid(),
                round(b.time.time() - p.create_time(), 1),
                kind,
                p.is_running(),
            ]
        except b.psutil.Error:
            pass


if __name__ == "__main__":
    for row in sample():
        print(*row)
