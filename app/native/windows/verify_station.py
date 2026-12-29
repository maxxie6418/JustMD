"""Launch only the opt-in format tests on a fresh, noninteractive window station.

Set JUSTMD_TEST_ALLOW_STATION=1 in the caller's environment, then run
python verify_station.py <justmd_native_windows-...exe> <new-log> [picker|menu].
A separate desktop on WinSta0 would still share the user's clipboard.
Neither this launcher nor the helper opens or inspects any clipboard.
"""
import ctypes as c
from ctypes import wintypes as w
import msvcrt
import os
from pathlib import Path
import re
import subprocess
import sys
from uuid import uuid4

sys.dont_write_bytecode = True
from verify_secondary import Handle, Process, Startup, bind, check, kernel, secondary, user

CREATE_NO_WINDOW = 0x08000000
GENERIC_ALL = 0x10000000
STATION_ACCESS = 0x02 | 0x04 | 0x08 | 0x20  # attributes, clipboard, desktops, atoms
CWF_CREATE_ONLY = 1
UOI_FLAGS, UOI_NAME = 1, 2
WSF_VISIBLE = 1
CASES = {
    "picker": "host::format::station::image::native_picker_cancel_and_accept",
    "menu": "host::format::station::menu::right_click_private_clipboard",
}


def verify(handle, expected, station=False):
    read = bind(user, "GetUserObjectInformationW", w.BOOL, Handle, c.c_int,
                c.c_void_p, w.DWORD, c.POINTER(w.DWORD))
    name, n = c.create_unicode_buffer(160), w.DWORD()
    check(read(handle, UOI_NAME, name, c.sizeof(name), c.byref(n)))
    if name.value != expected or name.value.casefold() == "winsta0":
        raise RuntimeError("Unexpected window station or desktop.")
    if station:
        flags = (w.DWORD * 3)()
        check(read(handle, UOI_FLAGS, flags, c.sizeof(flags), c.byref(n)))
        if flags[2] & WSF_VISIBLE:
            raise RuntimeError("Interactive window station refused.")


def launch(exe, log, desktop, case):
    args = [str(exe), CASES.get(case, "host::format::station::"), "--ignored",
            "--test-threads=1", "--nocapture", "--format=pretty"]
    if case:
        args.append("--exact")
    command = c.create_unicode_buffer(subprocess.list2cmdline(args))
    create = bind(kernel, "CreateProcessW", w.BOOL, w.LPCWSTR, w.LPWSTR, c.c_void_p,
                  c.c_void_p, w.BOOL, w.DWORD, c.c_void_p, w.LPCWSTR,
                  c.POINTER(Startup), c.POINTER(Process))
    close = bind(kernel, "CloseHandle", w.BOOL, Handle)
    with log.open("xb") as out, open(os.devnull, "rb") as inp:
        start, proc = Startup(), Process()
        start.cb, start.desktop, start.flags = c.sizeof(start), desktop, 0x100
        start.stdin = msvcrt.get_osfhandle(inp.fileno())
        start.stderr = start.stdout = msvcrt.get_osfhandle(out.fileno())
        for handle in (start.stdout, start.stdin):
            os.set_handle_inheritable(handle, True)
        check(create(str(exe), command, None, None, True, CREATE_NO_WINDOW, None,
                     None, c.byref(start), c.byref(proc)))
        close(proc.thread)
        try:
            wait = bind(kernel, "WaitForSingleObject", w.DWORD, Handle, w.DWORD)
            if wait(proc.process, 90000) != 0:
                check(bind(kernel, "TerminateProcess", w.BOOL, Handle, w.UINT)(proc.process, 124))
                wait(proc.process, 5000)
                raise TimeoutError("Only the isolated test process was stopped.")
            code = w.DWORD()
            check(bind(kernel, "GetExitCodeProcess", w.BOOL, Handle, c.POINTER(w.DWORD))(
                proc.process, c.byref(code)))
        finally:
            close(proc.process)
    print("Private test process", proc.pid, "exit", code.value, flush=True)
    if code.value:
        return code.value
    # A stale libtest executable that matches no cases also exits successfully.
    result = log.read_text(encoding="utf-8", errors="replace")
    count = 1 if case else len(CASES)
    if f"test result: ok. {count} passed;" not in result:
        raise RuntimeError("Expected format tests were not executed.")
    return 0


def isolate(exe, log, case):
    # This helper is a short-lived non-GUI process. Never change the caller's
    # station or make a desktop visible. No handles to interactive UI are passed.
    token = uuid4().hex
    name, desk = "JustMDStation_" + token, "JustMDDesktop_" + token
    os.environ["JUSTMD_TEST_STATION_TOKEN"] = token
    os.environ.pop("JUSTMD_TEST_LOCAL_FORMAT", None)
    current = bind(user, "GetProcessWindowStation", Handle)
    assign = bind(user, "SetProcessWindowStation", w.BOOL, Handle)
    original = check(current())
    create = bind(user, "CreateWindowStationW", Handle, w.LPCWSTR, w.DWORD,
                  w.DWORD, c.c_void_p)
    station = check(create(name, CWF_CREATE_ONLY, STATION_ACCESS, None))
    try:
        verify(station, name, station=True)
        check(assign(station))
        try:
            verify(check(current()), name, station=True)
            create_desktop = bind(user, "CreateDesktopW", Handle, w.LPCWSTR,
                                  c.c_void_p, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p)
            desktop = check(create_desktop(desk, None, None, 0, GENERIC_ALL, None))
            try:
                verify(desktop, desk)
                return launch(exe, log, name + "\\" + desk, case)
            finally:
                bind(user, "CloseDesktop", w.BOOL, Handle)(desktop)
        finally:
            check(assign(original))
    finally:
        bind(user, "CloseWindowStation", w.BOOL, Handle)(station)


def main(args):
    if os.environ.get("JUSTMD_TEST_ALLOW_STATION") != "1":
        raise RuntimeError("Private station tests require JUSTMD_TEST_ALLOW_STATION=1.")
    helper = args[:1] == ["--helper"]
    if helper:
        args = args[1:]
    if len(args) not in (2, 3) or len(args) == 3 and args[2] not in CASES:
        raise RuntimeError("Expected <test.exe> <new-log> [picker|menu].")
    exe, log = Path(args[0]).resolve(), Path(args[1]).resolve()
    if exe.parent.name != "deps" or not exe.is_file() or not re.fullmatch(
            r"justmd_native_windows-[a-f0-9]+\.exe", exe.name):
        raise RuntimeError("Expected the Windows Cargo test executable.")
    if helper:
        return isolate(exe, log, args[2] if len(args) == 3 else None)
    secondary()
    run = subprocess.run([sys.executable, str(Path(__file__).resolve()), "--helper",
                           str(exe), str(log), *args[2:]],
                          creationflags=CREATE_NO_WINDOW, check=False, capture_output=True)
    sys.stdout.buffer.write(run.stdout)
    sys.stderr.buffer.write(run.stderr)
    return run.returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
