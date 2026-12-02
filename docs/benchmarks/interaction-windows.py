"""Measure a Windows source-editing workflow with extracted release executables."""

import argparse
import base64
from contextlib import contextmanager, nullcontext
import ctypes
from datetime import datetime, timezone
import importlib.util
from io import BytesIO
import json
import os
from pathlib import Path
import socket
import statistics
import subprocess
import sys
import tempfile
import time

from PIL import ImageGrab
import psutil
import win32api
import win32con
import win32event
import win32gui
import win32process
import win32service


SCRIPT = Path(__file__).resolve()
spec = importlib.util.spec_from_file_location("open_file_benchmark", SCRIPT.with_name("compare-windows.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)
user32 = bench.user32
TEXT = "qabench"
NAVIGATION_PAUSE = .065
CHAR_HOLD = .060
CHAR_GAP = .120
SAVE_PAUSE = .080
POLL = .005


def private_desktop():
    if os.environ.get("NOTEBOARD_BENCH_DESKTOP"):
        bench.on_private_desktop()
        return
    name = f"NoteBoardInteraction{os.getpid()}"
    desktop = win32service.CreateDesktop(name, 0, win32con.GENERIC_ALL, None)
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = "WinSta0" + chr(92) + name
    env = dict(os.environ, NOTEBOARD_BENCH_DESKTOP=name)
    args = [sys.executable, "-u", str(SCRIPT), *sys.argv[1:]]
    process, thread, _, _ = win32process.CreateProcess(
        sys.executable, subprocess.list2cmdline(args), None, None, True, 0, env, None, startup)
    win32api.CloseHandle(thread)
    try:
        win32event.WaitForSingleObject(process, win32event.INFINITE)
        raise SystemExit(win32process.GetExitCodeProcess(process))
    finally:
        win32api.CloseHandle(process)
        desktop.CloseDesktop()


def wait(predicate, label, timeout=15, interval=POLL):
    deadline = time.perf_counter() + timeout
    while time.perf_counter() < deadline:
        if value := predicate():
            return value
        time.sleep(interval)
    raise RuntimeError(f"Timed out: {label}")


@contextmanager
def input_queue(hwnd):
    win32gui.PeekMessage(None, 0, 0, 0)
    own = win32api.GetCurrentThreadId()
    other, _ = win32process.GetWindowThreadProcessId(hwnd)
    if not user32.AttachThreadInput(own, other, True):
        raise ctypes.WinError()
    try:
        yield
    finally:
        user32.AttachThreadInput(own, other, False)


@contextmanager
def control():
    keys = (ctypes.c_ubyte * 256)()
    if not user32.GetKeyboardState(keys):
        raise ctypes.WinError()
    old = keys[win32con.VK_CONTROL]
    keys[win32con.VK_CONTROL] |= 0x80
    if not user32.SetKeyboardState(keys):
        raise ctypes.WinError()
    try:
        yield
    finally:
        keys[win32con.VK_CONTROL] = old
        user32.SetKeyboardState(keys)


def key(hwnd, vk, hold=0):
    scan = user32.MapVirtualKeyW(vk, 0)
    flags = 1 | (scan << 16)
    if vk in (win32con.VK_HOME, win32con.VK_END, win32con.VK_NEXT):
        flags |= 1 << 24
    win32gui.PostMessage(hwnd, win32con.WM_KEYDOWN, vk, flags)
    if hold:
        time.sleep(hold)
    win32gui.PostMessage(hwnd, win32con.WM_KEYUP, vk, flags | 0xc0000000)


def cdp_key(browser, vk, control_down=False, hold=0):
    if vk in (win32con.VK_END, win32con.VK_HOME):
        name = "End" if vk == win32con.VK_END else "Home"
        code = name
        text = None
    else:
        name = chr(vk).lower()
        code = "Key" + chr(vk)
        text = None if control_down else name
    attrs = dict(key=name, code=code, windowsVirtualKeyCode=vk,
                 modifiers=2 if control_down else 0)
    down = dict(**attrs, type="rawKeyDown" if text is None else "keyDown")
    if text is not None:
        down.update(text=text, unmodifiedText=text)
    for index, event in enumerate((down, dict(**attrs, type="keyUp"))):
        if index and hold:
            time.sleep(hold)
        browser.message += 1
        browser.ws.send(json.dumps(dict(id=browser.message, method="Input.dispatchKeyEvent",
                                        params=event)))


def browser_eval(browser, expression):
    browser.message += 1
    request = dict(id=browser.message, method="Runtime.evaluate", params=dict(
        expression=expression, returnByValue=True))
    browser.ws.send(json.dumps(request))
    while True:
        reply = json.loads(browser.ws.recv(timeout=4))
        if reply.get("id") == browser.message:
            return reply.get("result", {}).get("result", {}).get("value", False)


def focus_editor(hwnd, browser):
    with input_queue(hwnd):
        user32.SetActiveWindow(ctypes.c_void_p(hwnd))
        user32.SetFocus(ctypes.c_void_p(hwnd))
    if browser:
        wait(lambda: browser_eval(browser, '(() => {const e = document.querySelector(".cm-content"); '
                               'if (!e) return false; e.focus(); return document.activeElement === e})()'),
             "active CodeMirror source editor")
    else:
        # Use the existing Windows accessibility assemblies. This focus step
        # is outside both clocks and keeps typing in the source canvas.
        powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
        command = (
            "$ErrorActionPreference='Stop'; Add-Type -AssemblyName UIAutomationClient; "
            "Add-Type -AssemblyName UIAutomationTypes; "
            f"$root=[Windows.Automation.AutomationElement]::FromHandle([intptr]{hwnd}); "
            "$condition=New-Object Windows.Automation.PropertyCondition("
            "[Windows.Automation.AutomationElement]::NameProperty,'源码编辑器'); "
            "$editor=$root.FindFirst([Windows.Automation.TreeScope]::Descendants,$condition); "
            "if (!$editor) {throw 'Source editor is unavailable'}; $editor.SetFocus()"
        )
        encoded = base64.b64encode(command.encode("utf-16-le")).decode("ascii")
        subprocess.run([str(powershell), "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
                       check=True, timeout=12, creationflags=subprocess.CREATE_NO_WINDOW)


def dispatch_key(hwnd, browser, vk, control_down=False, hold=0):
    if browser:
        cdp_key(browser, vk, control_down, hold)
    else:
        key(hwnd, vk, hold)


def visible_text(reader, image):
    encoded = BytesIO()
    image.save(encoded, format="PNG", compress_level=1)
    reader.child.stdin.write(base64.b64encode(encoded.getbuffer()).decode("ascii") + "\n")
    reader.child.stdin.flush()
    text = reader.child.stdout.readline().strip()
    if text.startswith("ERROR ") or reader.child.poll() is not None:
        raise RuntimeError(f"Windows OCR failed: {text}")
    return "".join(map(str.casefold, filter(str.isalnum, text)))


def capture(browser, hwnd):
    return browser.capture() if browser else ImageGrab.grab(window=hwnd)


def modified_at(path, expected):
    try:
        if path.stat().st_size == len(expected) and path.read_bytes() == expected:
            return time.perf_counter()
    except (PermissionError, FileNotFoundError):
        pass


def sample(edition, executable, original, folder, reader, trial):
    env = bench.prepare_profile(folder)
    pathname = folder / "sample.js"
    pathname.write_bytes(original)
    settings_file = folder / "roaming/NoteBoard/settings.json"
    settings = json.loads(settings_file.read_text("utf-8"))
    settings["file"].update(forceManualSave=True, autoSaveMarkdown=False, autoSaveOther=False)
    settings_file.write_text(json.dumps(settings), "utf-8")
    browser = None
    if edition == "stable":
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = f"--remote-debugging-port={port}"
        browser = bench.WebFrame(port)
    argv = [str(executable), *([] if browser else ["--no-session"]), str(pathname)]
    proc = subprocess.Popen(argv, cwd=folder, env=env, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
    process = psutil.Process(proc.pid)
    try:
        hwnd = wait(lambda: bench.main_window(proc.pid), f"{edition} window", interval=.025)
        dpi = bench.size_window(hwnd)

        def ready():
            if not bench.viewport_dpi(hwnd):
                bench.size_window(hwnd)
            image = capture(browser, hwnd)
            return image is not None and reader.recognizes_sample(image)

        wait(ready, f"{edition} visible sample", interval=.08)
        background_cpu = psutil.cpu_percent(interval=.25)
        focus_editor(hwnd, browser)
        expected = original + TEXT.encode("ascii")
        transport = "CDP Input.dispatchKeyEvent (unawaited)" if browser else "Win32 PostMessage"

        @contextmanager
        def modifier():
            with (nullcontext() if browser else input_queue(hwnd)), (nullcontext() if browser else control()):
                yield

        print(dict(edition=edition, trial=trial, input_transport=transport), flush=True)
        with modifier():
            start = time.perf_counter()
            dispatch_key(hwnd, browser, win32con.VK_END, control_down=True)
            time.sleep(NAVIGATION_PAUSE)
        for letter in TEXT:
            dispatch_key(hwnd, browser, ord(letter.upper()), hold=CHAR_HOLD)
            time.sleep(CHAR_GAP)
        time.sleep(SAVE_PAUSE)
        if pathname.read_bytes() != original:
            raise RuntimeError("The source changed before the save key was sent.")
        with modifier():
            save_request = time.perf_counter()
            dispatch_key(hwnd, browser, ord("S"), control_down=True)
            save = time.perf_counter()
            try:
                end = wait(lambda: modified_at(pathname, expected), f"{edition} exact appended save", timeout=6)
            except RuntimeError:
                saved = pathname.read_bytes()
                editor = browser_eval(browser, '({active:document.activeElement.className, '
                                      'focus:getSelection()?.focusNode?.textContent, '
                                      'offset:getSelection()?.focusOffset, '
                                      'last:document.querySelector(".cm-content")?.textContent.slice(-120)})') if browser else None
                image = capture(browser, hwnd)
                visible = visible_text(reader, image) if image else ""
                print(dict(bytes=len(saved), unchanged=saved == original, last=saved[-120:],
                           editor=editor, ocr_first=visible[:160], ocr_last=visible[-300:]), flush=True)
                raise
        # Rendering methods can differ here because the capture is an untimed correctness check.
        final = wait(lambda: capture(browser, hwnd), f"{edition} screenshot")
        ocr = visible_text(reader, final)
        marker = "obs9999" in ocr and TEXT in ocr
        return dict(edition=edition, trial=trial, dpi=dpi, background_cpu_percent=background_cpu,
                    workflow_ms=round((end-start)*1000, 3), save_ms=round((end-save)*1000, 3),
                    save_dispatch_ms=round((save-save_request)*1000, 3),
                    preparation_ms=round((save_request-start)*1000, 3), exact_bytes=True,
                    visual_end_marker=marker, input_transport=transport,
                    capture="CDP screenshot" if browser else "PrintWindow")
    finally:
        try:
            if browser:
                browser.close()
        finally:
            bench.stop_tree(process)
            proc.wait(timeout=6)


def summarize(samples):
    summary = {}
    for metric in ("workflow_ms", "save_ms"):
        versions = {}
        for edition in ("stable", "candidate"):
            values = [row[metric] for row in samples if row["edition"] == edition]
            median = statistics.median(values)
            versions[edition] = dict(median=round(median, 3), minimum=min(values),
                                     maximum=max(values), median_absolute_deviation=round(
                                         statistics.median(abs(value-median) for value in values), 3))
        summary[metric] = versions
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("stable", "candidate", "out"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=4)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    private_desktop()
    guarded = {"noteboard.exe", "noteboard-cpui.exe", "noteboard-web.exe"}
    if any((p.info["name"] or "").lower() in guarded for p in psutil.process_iter(["name"])):
        raise RuntimeError("Another NoteBoard is open. Leave it untouched and retry later.")
    reference = json.loads(SCRIPT.with_name("windows-open-file.json").read_text("utf-8"))
    with tempfile.TemporaryDirectory(prefix="noteboard-interaction-", ignore_cleanup_errors=True) as temp, bench.Reader() as reader:
        root = Path(temp)
        products = {edition: root / edition for edition in ("stable", "candidate")}
        builds = {}
        for edition, folder in products.items():
            actual = bench.extract(getattr(args, edition).resolve(strict=True), folder)
            supplied = reference["builds"][edition]
            if any(actual[key] != supplied[key] for key in ("installer_sha256", "payload_sha256")):
                raise RuntimeError(f"{edition} does not match the published opening benchmark package.")
            builds[edition] = dict(**actual, source_revision=supplied["source_revision"])
        path = next(path for path in bench.write_workloads(root / "workload") if path.suffix == ".js")
        assert bench.sha256(path) == reference["workloads"]["js"]["sha256"]
        original = path.read_bytes()
        result = dict(measured_utc=datetime.now(timezone.utc).isoformat(), hardware=bench.hardware(),
                      builds=builds, viewport_dip=bench.VIEWPORT, ocr_language=reader.language,
                      workload=dict(**reference["workloads"]["js"], lines=original.count(b"\n")+1),
                      injected_text=TEXT, navigation_pause_ms=NAVIGATION_PAUSE*1000,
                      character_hold_ms=CHAR_HOLD*1000, character_gap_ms=CHAR_GAP*1000,
                      save_pause_ms=SAVE_PAUSE*1000,
                      disk_poll_ms=POLL*1000, samples=[])
        for trial in range(1, args.rounds+1):
            order = tuple(products) if trial % 2 else tuple(reversed(products))
            for edition in order:
                row = sample(edition, products[edition] / "noteboard.exe", original,
                             root / f"trial-{trial}-{edition}", reader, trial)
                result["samples"].append(row)
                print(json.dumps(row, ensure_ascii=False), flush=True)
            result["summary"] = summarize(result["samples"])
            args.out.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", "utf-8")


if __name__ == "__main__":
    main()
