"""Paired Windows release runs for the editor, reusing the opening and input probes."""
import argparse
from datetime import datetime, timezone
import importlib.util
import json
from pathlib import Path
import shutil
import tempfile

import psutil
import websockets

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("interaction", HERE / "interaction-windows.py")
interaction = importlib.util.module_from_spec(spec)
spec.loader.exec_module(interaction)
bench = interaction.bench
interaction.SCRIPT = Path(__file__).resolve()

# Older websockets releases pass the unsupported proxy argument on to socket.
if int(websockets.__version__.split('.')[0]) < 15:
    connect = bench.connect
    bench.connect = lambda url, proxy=None, **kw: connect(url, max_size=16 * 1024 * 1024, **kw)


def workloads(folder):
    md, js, html = bench.write_workloads(folder)
    repo = HERE.parent.parent
    note = folder / 'guide.nb'
    source = (repo / 'src/features/welcome/showcase.nb').read_text('utf-8')
    assert '欢迎使用 NoteBoard' in source
    note.write_bytes(source.replace('欢迎使用 NoteBoard', bench.MARKER, 1).encode())
    shutil.copytree(repo / 'examples/assets', folder / 'assets')
    text = folder / 'journal.txt'
    text.write_bytes((bench.MARKER + '\n' + ''.join(
        f'[{i:05}] 记录编辑器的加载、显示与交互。\n' for i in range(50000))).encode())
    return [note, md, js, html, text]


def check_other_apps(allowed, native_hash):
    for process in psutil.process_iter(['name']):
        name = (process.info['name'] or '').lower()
        if name not in {'noteboard.exe', 'noteboard-cpui.exe', 'noteboard-web.exe'}:
            continue
        # The CPUI shell is independent of the stable WebView single-instance
        # mutex. Only allow explicitly named, byte-identical native shells.
        if process.pid not in allowed or bench.sha256(Path(process.exe())) != native_hash:
            raise RuntimeError('Another NoteBoard instance is open.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('stable', 'candidate', 'out'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--rounds', type=int, default=4)
    parser.add_argument('--allow-native-pid', type=int, action='append', default=[])
    parser.add_argument('--resume', action='store_true')
    args = parser.parse_args()
    if args.rounds <= 0:
        parser.error('rounds must be positive')
    interaction.private_desktop()
    with tempfile.TemporaryDirectory(prefix='noteboard-editor-', ignore_cleanup_errors=True) as temp, bench.Reader() as reader:
        root = Path(temp)
        products = {role: root / role for role in ('stable', 'candidate')}
        builds = {role: bench.extract(getattr(args, role).resolve(), folder) for role, folder in products.items()}
        check_other_apps(args.allow_native_pid, builds['candidate']['payload_sha256']['noteboard.exe'])
        paths = workloads(root / 'fixtures')
        inputs = {p.suffix[1:]: dict(bytes=p.stat().st_size, sha256=bench.sha256(p)) for p in paths}
        original = next(p for p in paths if p.suffix == '.js').read_bytes()
        data = dict(measured_utc=datetime.now(timezone.utc).isoformat(), hardware=bench.hardware(),
                    ocr_language=reader.language, viewport_dip=bench.VIEWPORT, builds=builds,
                    workloads=inputs, memory_points_s=bench.MEMORY_POINTS, opens=[], edits=[])
        if args.resume and args.out.is_file():
            previous = json.loads(args.out.read_text('utf-8'))
            for k in ('hardware', 'workloads', 'builds'):
                if previous[k] != data[k]:
                    raise ValueError('Incompatible earlier results')
            data = previous
        for t in range(args.rounds):
            order = list(products) if t % 2 == 0 else list(reversed(products))
            offset = t % len(paths)
            for path in [*paths[offset:], *paths[:offset], None]:
                group = 'edits' if path is None else 'opens'
                for role in order:
                    ext = path.suffix[1:] if path else 'js'
                    if any(r['edition'] == role and r['trial'] == t+1 and r.get('file', 'js') == ext
                           for r in data[group]):
                        continue
                    exe = products[role] / 'noteboard.exe'
                    folder = root / f'{group}-{t}-{role}-{ext}'
                    print(group, t+1, ext, role, flush=True)
                    if path is None:
                        row = interaction.sample(role, exe, original, folder, reader, t+1)
                    else:
                        row = bench.sample(role, exe, path, folder, reader, t+1)
                        if bench.sha256(path) != inputs[ext]['sha256']:
                            raise RuntimeError('Input changed during the opening test.')
                    data[group].append(row)
                    print({k: v for k, v in row.items() if k != 'snapshots'}, flush=True)
                    args.out.write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main()
