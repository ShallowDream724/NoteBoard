"""Measure the Windows home screen and five local text tabs on a private desktop."""
import argparse
import base64
from datetime import datetime, timezone
import importlib.util
import json
import os
from pathlib import Path
import socket
import statistics
import subprocess
import tempfile
import time

import psutil

SCRIPT = Path(__file__).resolve()
spec = importlib.util.spec_from_file_location("editor", SCRIPT.with_name("editor-windows.py"))
editor = importlib.util.module_from_spec(spec)
spec.loader.exec_module(editor)
interaction = editor.interaction
interaction.SCRIPT = SCRIPT
bench = editor.bench


def native_labels(hwnd):
    """Read CPUI tab and home action names after the last memory snapshot."""
    shell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    script = (
        "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; Add-Type -AssemblyName UIAutomationClient; "
        "Add-Type -AssemblyName UIAutomationTypes; "
        f"$root=[Windows.Automation.AutomationElement]::FromHandle([intptr]{hwnd}); "
        "$all=$root.FindAll([Windows.Automation.TreeScope]::Descendants,"
        "[Windows.Automation.Condition]::TrueCondition); "
        "$names=foreach($item in $all){$item.Current.Name}; "
        "[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($names -join [char]10)))"
    )
    command = base64.b64encode(script.encode("utf-16-le")).decode()
    output = subprocess.check_output([shell, "-NoProfile", "-NonInteractive", "-EncodedCommand", command],
                                     timeout=15, creationflags=subprocess.CREATE_NO_WINDOW)
    return base64.b64decode(output).decode()


def verify(browser, hwnd, paths, reader):
    image = interaction.capture(browser, hwnd)
    if image is None:
        raise RuntimeError("Missing verification frame")
    labels = interaction.browser_eval(browser, "document.body.innerText") if browser else native_labels(hwnd)
    expected = [p.name for p in paths] or ["打开文件夹", "打开文件"]
    missing = [name for name in expected if name not in (
        labels.replace("打开文件夹", "") if name == "打开文件" else labels
    )]
    if missing:
        raise RuntimeError(f"Missing labels {missing}, found {labels[:400]!r}")
    if paths and not reader.recognizes_sample(image):
        raise RuntimeError(f"Active document marker missing: {reader.last_text}")
    return expected


def sample(role, exe, paths, folder, reader, trial):
    env = bench.prepare_profile(folder)
    browser = None
    args = [str(exe)]
    if role == "stable":
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = f"--remote-debugging-port={port}"
        browser = bench.WebFrame(port)
    else:
        args.append("--no-session")
    args.extend(map(str, paths))
    begin = time.perf_counter()
    proc = subprocess.Popen(args, cwd=folder, env=env, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
    root = psutil.Process(proc.pid)
    try:
        hwnd = interaction.wait(lambda: bench.main_window(proc.pid), "main window", timeout=5)
        dpi = bench.size_window(hwnd)
        snapshots = []
        for target in bench.MEMORY_POINTS:
            while (remaining := begin + target - time.perf_counter()) > 0:
                if not dpi or bench.viewport_dpi(hwnd) != dpi:
                    if snapshots:
                        raise RuntimeError("Viewport changed during sampling")
                    dpi = bench.size_window(hwnd)
                time.sleep(min(remaining, bench.INTERVAL))
            elapsed = time.perf_counter() - begin
            if elapsed - target > .25 or not dpi or bench.viewport_dpi(hwnd) != dpi:
                raise RuntimeError("Missed memory observation window or target viewport")
            snapshots.append(dict(time_s=round(elapsed, 3), **bench.measure_tree(root)))
        labels = verify(browser, hwnd, paths, reader)
        row = dict(edition=role, trial=trial, scenario="tabs" if paths else "home", dpi=dpi,
                   verified_labels=labels, snapshots=snapshots)
        for key in ("private_mib", "working_set_mib", "processes", "webviews"):
            row[key] = round(statistics.median(s[key] for s in snapshots), 2)
        return row
    finally:
        try:
            if browser:
                browser.close()
        finally:
            bench.stop_tree(root)
            proc.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("stable", "candidate", "out"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--allow-native-pid", type=int, action="append", default=[])
    parser.add_argument("--only", choices=("home", "tabs"))
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("rounds must be positive")
    interaction.private_desktop()
    with tempfile.TemporaryDirectory(prefix="noteboard-session-", ignore_cleanup_errors=True) as temp, bench.Reader() as reader:
        root = Path(temp)
        products = {role: root / role for role in ("stable", "candidate")}
        builds = {role: bench.extract(getattr(args, role).resolve(), folder) for role, folder in products.items()}
        editor.check_other_apps(args.allow_native_pid, builds["candidate"]["payload_sha256"]["noteboard.exe"])
        paths = [root / f"note{i}.txt" for i in range(1, 6)]
        for path in paths:
            path.write_bytes((bench.MARKER + "\n" + "".join(
                f"{path.stem} 第 {i} 条观察记录，整理当天的天气与风向。\n" for i in range(1, 81))).encode())
        inputs = {p.name: dict(bytes=p.stat().st_size, sha256=bench.sha256(p)) for p in paths}
        data = dict(measured_utc=datetime.now(timezone.utc).isoformat(), hardware=bench.hardware(),
                    viewport_dip=bench.VIEWPORT, memory_points_s=bench.MEMORY_POINTS,
                    builds=builds, workloads=inputs, ocr_language=reader.language, samples=[])
        for trial in range(1, args.rounds + 1):
            for scenario in ([args.only] if args.only else ["home", "tabs"]):
                files = paths if scenario == "tabs" else []
                for role in (products if trial % 2 else reversed(products)):
                    folder = root / f"{scenario}-{trial}-{role}"
                    print(scenario, trial, role, flush=True)
                    row = sample(role, products[role] / "noteboard.exe", files, folder, reader, trial)
                    if any(bench.sha256(p) != inputs[p.name]["sha256"] for p in files):
                        raise RuntimeError("Fixture changed during session")
                    data["samples"].append(row)
                    print({k: v for k, v in row.items() if k != "snapshots"}, flush=True)
                    args.out.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
