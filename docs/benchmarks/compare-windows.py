"""Measure Windows release builds on a private desktop. See README.md."""
import argparse
import base64
import ctypes
from ctypes import wintypes
from datetime import datetime, timezone
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import platform
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import time
from urllib.request import ProxyHandler, build_opener
import winreg

from PIL import Image, ImageGrab
import psutil
import pywintypes
from websockets.sync.client import connect
import win32api
import win32con
import win32event
import win32gui
import win32process
import win32service


MARKER = '观测记录北风图谱'
RECOGNIZED_MARKER = '北风图谱'
INTERVAL = .05
MEMORY_POINTS = (6, 6.25, 6.5, 6.75, 7)
VIEWPORT = (1100, 720)
MIB = 1024 ** 2
user32 = ctypes.windll.user32
user32.GetDpiForWindow.argtypes = (wintypes.HWND,)
user32.IsZoomed.argtypes = (wintypes.HWND,)
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))


def on_private_desktop():
    name = f'NoteBoardReleaseBench{os.getpid()}'
    if desktop_name := os.environ.get('NOTEBOARD_BENCH_DESKTOP'):
        handle = win32service.GetThreadDesktop(win32api.GetCurrentThreadId())
        value = ctypes.create_unicode_buffer(256)
        result = user32.GetUserObjectInformationW(
            ctypes.c_void_p(int(handle)), 2, value, ctypes.sizeof(value), None)
        if not result or value.value != desktop_name:
            raise RuntimeError('Benchmark must run on its private desktop.')
        return
    desktop = win32service.CreateDesktop(name, 0, win32con.GENERIC_ALL, None)
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = 'WinSta0' + chr(92) + name
    args = [sys.executable, '-u', str(Path(__file__).resolve()), *sys.argv[1:]]
    env = dict(os.environ, NOTEBOARD_BENCH_DESKTOP=name)
    process, thread, _, _ = win32process.CreateProcess(
        sys.executable, subprocess.list2cmdline(args), None, None, True, 0, env, None, startup)
    win32api.CloseHandle(thread)
    try:
        win32event.WaitForSingleObject(process, win32event.INFINITE)
        raise SystemExit(win32process.GetExitCodeProcess(process))
    finally:
        win32api.CloseHandle(process)
        desktop.CloseDesktop()


def main_window(pid):
    candidates = []

    def add(hwnd, _):
        if win32process.GetWindowThreadProcessId(hwnd)[1] != pid or not win32gui.IsWindowVisible(hwnd):
            return
        left, top, right, bottom = win32gui.GetWindowRect(hwnd)
        if win32gui.GetWindowText(hwnd) and right - left > 180 and bottom - top > 120:
            candidates.append(hwnd)

    try:
        win32gui.EnumWindows(add, 0)
    except pywintypes.error as error:
        if error.winerror:
            raise
    return next(iter(candidates), None)


def size_window(hwnd):
    if user32.IsZoomed(hwnd):
        win32gui.ShowWindow(hwnd, win32con.SW_RESTORE)
    win32gui.SetWindowPos(hwnd, 0, 0, 0, 0, 0,
                         win32con.SWP_NOSIZE | win32con.SWP_NOZORDER | win32con.SWP_NOACTIVATE)
    left, top, right, bottom = win32gui.GetWindowRect(hwnd)
    _, _, client_w, client_h = win32gui.GetClientRect(hwnd)
    dpi = user32.GetDpiForWindow(hwnd)
    desired_w, desired_h = (round(d * dpi / 96) for d in VIEWPORT)
    win32gui.SetWindowPos(
        hwnd, 0, 0, 0, desired_w + right - left - client_w, desired_h + bottom - top - client_h,
        win32con.SWP_NOMOVE | win32con.SWP_NOZORDER | win32con.SWP_NOACTIVATE)
    return viewport_dpi(hwnd)


def viewport_dpi(hwnd):
    dpi = user32.GetDpiForWindow(hwnd)
    _, _, width, height = win32gui.GetClientRect(hwnd)
    if (width, height) == tuple(round(d * dpi / 96) for d in VIEWPORT):
        return dpi


class Reader:
    def __enter__(self):
        shell = Path(os.environ['SystemRoot']) / 'System32/WindowsPowerShell/v1.0/powershell.exe'
        self.child = subprocess.Popen(
            [str(shell), '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File',
             str(Path(__file__).with_name('read-frame.ps1'))],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding='utf-8',
            creationflags=subprocess.CREATE_NO_WINDOW)
        ready = self.child.stdout.readline().strip()
        if not ready.startswith('READY '):
            self.__exit__()
            raise RuntimeError(f'Windows OCR failed to initialize: {ready}')
        self.language = ready.removeprefix('READY ')
        return self

    def __exit__(self, *_):
        self.child.stdin.close()
        self.child.wait(timeout=5)
        self.child.stdout.close()

    def recognizes_sample(self, image):
        # All samples put the identifying text in the first visible rows.
        crop = image.crop((0, 0, image.width, round(image.height * .65)))
        encoded = BytesIO()
        crop.save(encoded, format='PNG', compress_level=1)
        self.child.stdin.write(base64.b64encode(encoded.getbuffer()).decode('ascii') + chr(10))
        self.child.stdin.flush()
        text = self.child.stdout.readline().strip()
        if text.startswith('ERROR ') or self.child.poll() is not None:
            raise RuntimeError(f'Windows OCR failed: {text}')
        normalized = ''.join(map(str.casefold, filter(str.isalnum, text)))
        self.last_text = normalized[:200]
        return RECOGNIZED_MARKER in normalized and '增强字体包未安装' not in normalized


class WebFrame:
    def __init__(self, port):
        self.port = port
        self.ws = None
        self.opener = build_opener(ProxyHandler({}))
        self.message = 0

    def capture(self):
        if self.ws is None:
            try:
                with self.opener.open(f'http://127.0.0.1:{self.port}/json/list', timeout=.3) as response:
                    pages = json.load(response)
            except OSError:
                return None
            url = next((p['webSocketDebuggerUrl'] for p in pages if p.get('type') == 'page'
                        and 'webSocketDebuggerUrl' in p), None)
            if url is None:
                return None
            self.ws = connect(url, proxy=None, open_timeout=2, close_timeout=1)
        self.message += 1
        self.ws.send(json.dumps(dict(id=self.message, method='Page.captureScreenshot',
                                     params=dict(format='png', fromSurface=True))))
        while True:
            reply = json.loads(self.ws.recv(timeout=4))
            if reply.get('id') == self.message:
                if 'result' not in reply:
                    return None
                return Image.open(BytesIO(base64.b64decode(reply['result']['data'])))

    def close(self):
        if self.ws:
            self.ws.close()


def measure_tree(root):
    measurements = []
    for proc in [root, *root.children(recursive=True)]:
        try:
            stats = proc.memory_info()
            measurements.append((stats.private, stats.rss, 'webview2' in proc.name().lower()))
        except psutil.NoSuchProcess:
            continue
    return dict(private_mib=sum(row[0] for row in measurements) / MIB,
                working_set_mib=sum(row[1] for row in measurements) / MIB,
                processes=len(measurements), webviews=sum(row[2] for row in measurements))


def prepare_profile(folder):
    for child in ('roaming/NoteBoard', 'local', 'web'):
        (folder / child).mkdir(parents=True)
    fonts = {f'{key}FontFamily': 'Consolas' if key == 'mono' else 'Segoe UI'
             for key in ('mono', 'content', 'explorer', 'ui')}
    fonts.update({f'{key}FontFamilyZh': 'Microsoft YaHei UI'
                  for key in ('mono', 'content', 'explorer', 'ui')})
    settings = dict(schemaVersion=1, revision=1, typography=fonts,
                    appearance=dict(themeMode='chen-guang'), file=dict(restoreSession=False))
    (folder / 'roaming/NoteBoard/settings.json').write_text(json.dumps(settings), encoding='utf-8')
    env = dict(os.environ, APPDATA=str(folder / 'roaming'), LOCALAPPDATA=str(folder / 'local'),
               WEBVIEW2_USER_DATA_FOLDER=str(folder / 'web'))
    for key in ('CPUI_TRACE', 'NOTEBOARD_CPUI_COMPANION', 'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'):
        env.pop(key, None)
    return env


def stop_tree(root):
    # Tauri normally persists shell-known-folder window layout on clean exit.
    # Terminate only this test launch and the descendants it created.
    try:
        children = root.children(recursive=True)
    except psutil.NoSuchProcess:
        return
    for proc in [root, *reversed(children)]:
        try:
            proc.terminate()
        except psutil.NoSuchProcess:
            continue
    psutil.wait_procs([root, *children], timeout=4)


def sample(role, exe, workload, folder, reader, trial):
    env = prepare_profile(folder)
    uses_web = role == 'stable' or workload.suffix == '.html'
    browser = None
    if uses_web:
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            port = listener.getsockname()[1]
        env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = f'--remote-debugging-port={port}'
        browser = WebFrame(port)
    args = [str(exe), *([] if role == 'stable' else ['--no-session']), str(workload)]
    samples = []
    hwnd = None
    dpi = None
    ready = None
    background_cpu_percent = psutil.cpu_percent(interval=.25)
    begin = time.perf_counter()
    proc = subprocess.Popen(args, cwd=workload.parent, env=env, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
    root = psutil.Process(proc.pid)
    try:
        while time.perf_counter() - begin < 20:
            if proc.poll() is not None:
                raise RuntimeError(f'{role} exited before benchmark completion ({proc.returncode}).')
            elapsed = time.perf_counter() - begin
            if len(samples) < len(MEMORY_POINTS) and elapsed >= MEMORY_POINTS[len(samples)]:
                samples.append(dict(time_s=round(elapsed, 3), **measure_tree(root)))
            if hwnd is None and (hwnd := main_window(proc.pid)):
                first_window_ms = round((time.perf_counter() - begin) * 1000)
                dpi = size_window(hwnd)
            if hwnd and ready is None:
                # The application can restore its saved placement during startup.
                if dpi is None or viewport_dpi(hwnd) != dpi:
                    dpi = size_window(hwnd)
                if dpi is not None:
                    image = browser.capture() if browser else ImageGrab.grab(window=hwnd)
                    captured_ms = round((time.perf_counter() - begin) * 1000)
                    if image and viewport_dpi(hwnd) == dpi and reader.recognizes_sample(image):
                        ready = captured_ms
            if ready and len(samples) == len(MEMORY_POINTS):
                break
            time.sleep(INTERVAL)
        if ready is None:
            preview = getattr(reader, 'last_text', '')
            raise RuntimeError(f'First viewport never showed the sample text: {role} {workload.suffix}: {preview}')
        if len(samples) != len(MEMORY_POINTS) or any(
            abs(row['time_s'] - target) > .25 for row, target in zip(samples, MEMORY_POINTS)
        ):
            raise RuntimeError('A memory snapshot missed its observation window by more than 250 ms.')
        result = dict(edition=role, file=workload.suffix[1:], trial=trial, dpi=dpi,
                      background_cpu_percent=background_cpu_percent,
                      window_ms=first_window_ms, readable_ms=ready, snapshots=samples)
        for metric in ('private_mib', 'working_set_mib', 'processes', 'webviews'):
            result[metric] = round(statistics.median(row[metric] for row in samples), 2)
        return result
    finally:
        try:
            if browser:
                browser.close()
        finally:
            stop_tree(root)
            proc.wait(timeout=5)


def sha256(file):
    with file.open('rb') as content:
        return hashlib.file_digest(content, 'sha256').hexdigest()


def extract(installer, folder):
    installer_hash = sha256(installer)
    seven_zip = shutil.which('7z') or str(Path(os.environ['ProgramFiles']) / '7-Zip/7z.exe')
    subprocess.run([seven_zip, 'x', '-y', '-bso0', f'-o{folder}', str(installer),
                    'noteboard.exe', 'noteboard-web.exe', 'pdfium.dll'], check=True,
                   creationflags=subprocess.CREATE_NO_WINDOW)
    hashes = {path.name: sha256(path) for path in sorted(folder.iterdir())}
    if 'noteboard.exe' not in hashes:
        raise RuntimeError('Installer lacks the desktop executable.')
    if installer_hash != sha256(installer):
        raise RuntimeError('Installer changed during extraction.')
    return dict(installer=installer.name, installer_sha256=installer_hash, payload_sha256=hashes)


def write_workloads(folder):
    folder.mkdir()
    lead = f'# {MARKER}\n\n下面三项在同一个文档里阅读。\n\n| 事件 | 留存 |\n|---|---|\n| 首次 | 是 |\n\n'
    md = lead + '\n'.join(f'第 {i} 条观察：比较采样时刻和原始记录。\n' for i in range(1, 81))
    js = f'const heading = "{MARKER}";\n' + '\n'.join(
        f'const obs{i} = {{ display: "{MARKER if i < 4 else "观测值"}", value: {i} }};'
        for i in range(1, 10000))
    html = (f'<!doctype html><meta charset="utf-8"><title>本地预览</title><h1>{MARKER}</h1>'
            '<p>同一份本地网页，用来核对网页预览已就绪。</p>')
    paths = [folder / f'sample.{suffix}' for suffix in ('md', 'js', 'html')]
    for path, text in zip(paths, (md, js, html)):
        path.write_bytes(text.encode())
    return paths


def hardware():
    key = chr(92).join(('HARDWARE', 'DESCRIPTION', 'System', 'CentralProcessor', '0'))
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key) as handle:
        name = winreg.QueryValueEx(handle, 'ProcessorNameString')[0].strip()
    webview = chr(92).join(('SOFTWARE', 'WOW6432Node', 'Microsoft', 'EdgeUpdate', 'Clients',
                            '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'))
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, webview) as handle:
            webview_version = winreg.QueryValueEx(handle, 'pv')[0]
    except FileNotFoundError:
        webview = chr(92).join(('SOFTWARE', 'Microsoft', 'EdgeUpdate', 'Clients',
                               '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'))
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, webview) as handle:
            webview_version = winreg.QueryValueEx(handle, 'pv')[0]
    display_adapters = set()
    for index in range(16):
        try:
            adapter = win32api.EnumDisplayDevices(None, index)
        except pywintypes.error:
            break
        display_adapters.add(adapter.DeviceString)
    return dict(os_version=platform.version(), cpu=name, ram_gib=round(psutil.virtual_memory().total / 1024 ** 3, 1),
                logical_cpus=psutil.cpu_count(), physical_cores=psutil.cpu_count(logical=False),
                webview2_version=webview_version, display_adapters=sorted(display_adapters))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('stable', 'candidate', 'out'):
        parser.add_argument(f'--{name}', type=Path, required=True)
    parser.add_argument('--candidate-revision', required=True)
    parser.add_argument('--stable-revision', required=True)
    parser.add_argument('--rounds', type=int, default=4)
    parser.add_argument('--only', choices=('md', 'js', 'html'))
    opts = parser.parse_args()
    if opts.rounds < 1:
        parser.error('--rounds must be positive')
    on_private_desktop()
    active = {'noteboard.exe', 'noteboard-cpui.exe', 'noteboard-web.exe'}
    if any((p.info['name'] or '').lower() in active for p in psutil.process_iter(['name'])):
        raise RuntimeError('An existing NoteBoard process is open. The benchmark leaves it untouched.')
    with tempfile.TemporaryDirectory(prefix='noteboard-bench-', ignore_cleanup_errors=True) as temp, Reader() as reader:
        root = Path(temp)
        products = {role: root / role for role in ('stable', 'candidate')}
        inputs = {role: extract(getattr(opts, role).resolve(), folder) for role, folder in products.items()}
        inputs['stable']['source_revision'] = opts.stable_revision
        inputs['candidate']['source_revision'] = opts.candidate_revision
        paths = write_workloads(root / 'files')
        if opts.only:
            paths = [path for path in paths if path.suffix[1:] == opts.only]
        result = dict(measured_utc=datetime.now(timezone.utc).isoformat(),
                      hardware=hardware(), ocr_language=reader.language, viewport_dip=VIEWPORT,
                      nominal_memory_points_s=MEMORY_POINTS, builds=inputs,
                      workloads={path.suffix[1:]: dict(bytes=path.stat().st_size, sha256=sha256(path))
                                 for path in paths}, samples=[])
        for n in range(opts.rounds):
            cases = paths[n % len(paths):] + paths[:n % len(paths)]
            order = list(products) if n % 2 == 0 else list(reversed(products))
            for path in cases:
                for role in order:
                    row = sample(role, products[role] / 'noteboard.exe', path,
                                 root / f'trial-{len(result["samples"])}', reader, n + 1)
                    result['samples'].append(row)
                    print({k: v for k, v in row.items() if k != 'snapshots'}, flush=True)
                    opts.out.write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main()
