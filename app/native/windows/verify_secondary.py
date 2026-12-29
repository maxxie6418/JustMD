"""Run a compiled Windows test binary on a private, non-input desktop.

Usage: python native/windows/verify_secondary.py <test.exe> <log> [libtest options]
No desktop switch, foreground automation, cursor positioning or keystrokes.
"""
import ctypes as c
from ctypes import wintypes as w
import msvcrt
import os
from pathlib import Path
import subprocess
import sys
from uuid import uuid4

user = c.WinDLL("user32", use_last_error=True)
kernel = c.WinDLL("kernel32", use_last_error=True)
Handle = w.HANDLE


def bind(dll, name, result, *args):
    func = getattr(dll, name)
    func.argtypes, func.restype = args, result
    return func


class Monitor(c.Structure):
    _fields_ = [("size", w.DWORD), ("screen", w.RECT), ("work", w.RECT),
                ("flags", w.DWORD), ("name", w.WCHAR * 32)]


class Startup(c.Structure):
    _fields_ = [("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR),
                ("title", w.LPWSTR), ("size", w.DWORD * 7), ("flags", w.DWORD),
                ("show", w.WORD), ("extra", w.WORD), ("bytes", c.c_void_p),
                ("stdin", Handle), ("stdout", Handle), ("stderr", Handle)]


class Process(c.Structure):
    _fields_ = [("process", Handle), ("thread", Handle),
                ("pid", w.DWORD), ("tid", w.DWORD)]


def check(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


def secondary():
    callback = c.WINFUNCTYPE(w.BOOL, Handle, Handle, c.POINTER(w.RECT), w.LPARAM)
    info = bind(user, "GetMonitorInfoW", w.BOOL, Handle, c.POINTER(Monitor))
    devices = []

    @callback
    def collect(handle, dc, bounds, tag):
        item = Monitor(c.sizeof(Monitor))
        if info(handle, c.byref(item)) and not item.flags & 1:
            devices.append(item)
        return True

    user.SetProcessDPIAware()
    check(bind(user, "EnumDisplayMonitors", w.BOOL, Handle, c.c_void_p, callback, w.LPARAM)(
        None, None, collect, 0))
    if not devices:
        raise RuntimeError("No secondary display, cancelling the window tests.")
    display = devices[0]
    r = display.work
    print(display.name, r.left, r.top, r.right, r.bottom, flush=True)
    os.environ["JUSTMD_TEST_WORK_AREA"] = f"{r.left},{r.top},{r.right},{r.bottom}"


def run(exe, log, args):
    if exe.parent.name != "deps" or not exe.name.startswith("justmd_native_windows-") or not exe.is_file():
        raise RuntimeError("Expected the Cargo test executable in target/<profile>/deps.")
    secondary()
    name = "JustMDValidation_" + uuid4().hex
    create = bind(user, "CreateDesktopW", Handle, w.LPCWSTR, c.c_void_p, c.c_void_p,
                  w.DWORD, w.DWORD, c.c_void_p)
    close = bind(user, "CloseDesktop", w.BOOL, Handle)
    launch = bind(kernel, "CreateProcessW", w.BOOL, w.LPCWSTR, w.LPWSTR, c.c_void_p,
                  c.c_void_p, w.BOOL, w.DWORD, c.c_void_p, w.LPCWSTR,
                  c.POINTER(Startup), c.POINTER(Process))
    desktop = check(create(name, None, None, 0, 0x10000000, None))
    try:
        with log.open("xb") as out, open(os.devnull, "rb") as inp:
            start, result = Startup(), Process()
            start.cb, start.desktop, start.flags = c.sizeof(start), name, 0x100
            start.stdin = msvcrt.get_osfhandle(inp.fileno())
            start.stderr = start.stdout = msvcrt.get_osfhandle(out.fileno())
            for handle in (start.stdout, start.stdin):
                os.set_handle_inheritable(handle, True)
            cmd = c.create_unicode_buffer(subprocess.list2cmdline([str(exe), *args]))
            check(launch(str(exe), cmd, None, None, True, 0x08000000, None, None,
                         c.byref(start), c.byref(result)))
            release = bind(kernel, "CloseHandle", w.BOOL, Handle)
            release(result.thread)
            try:
                wait = bind(kernel, "WaitForSingleObject", w.DWORD, Handle, w.DWORD)
                timeout = 22000 if "--exact" in args and any("native_picker_cancel_and_accept" in arg for arg in args) else 300000
                if wait(result.process, timeout) != 0:
                    bind(kernel, "TerminateProcess", w.BOOL, Handle, w.UINT)(result.process, 124)
                    raise TimeoutError("Only the isolated test process was stopped.")
                code = w.DWORD()
                check(bind(kernel, "GetExitCodeProcess", w.BOOL, Handle, c.POINTER(w.DWORD))(
                    result.process, c.byref(code)))
                print("Test process", result.pid, "exit", code.value, flush=True)
                return code.value
            finally:
                release(result.process)
    finally:
        close(desktop)


if __name__ == "__main__":
    sys.exit(run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]), sys.argv[3:]))
