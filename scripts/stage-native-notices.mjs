// Keep the upstream notices with the exact packages Cargo resolved for this executable.
import { execFileSync } from 'node:child_process';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { dirname, isAbsolute, join, relative, sep } from 'node:path';

async function packageNotices(pkg) {
  const root = dirname(pkg.manifest_path);
  const files = new Set();
  if (pkg.license_file) files.add(join(root, pkg.license_file));
  const top = await readdir(root, { withFileTypes: true });
  for (const entry of top) {
    if (entry.isFile() && /^(?:licen[sc]e|copying|copyright|notice|third[_-]party[_-]notices?|OFL)(?:$|[-_.])/i.test(entry.name)) {
      files.add(join(root, entry.name));
    } else if (entry.isDirectory() && /^(?:licenses|third[_-]party[_-]licenses)$/i.test(entry.name)) {
      for (const file of await readdir(join(root, entry.name), { recursive: true, withFileTypes: true })) {
        if (file.isFile()) files.add(join(file.parentPath, file.name));
      }
    }
  }
  let text = [pkg.name + ' ' + pkg.version, pkg.license, pkg.repository].filter(Boolean).join('\n') + '\n';
  for (const path of [...files].sort()) {
    text += '\n' + relative(root, path).replaceAll('\\', '/') + '\n' + (await readFile(path, 'utf8')).trimEnd() + '\n';
  }
  return text;
}

export async function stageNativeNotices(root, runtime) {
  const rust = execFileSync('rustc', ['-vV'], { encoding: 'utf8' });
  const host = /^host: (.+)$/m.exec(rust)?.[1].trim();
  if (!host) throw new Error('Could not determine the native build target.');
  const graph = JSON.parse(execFileSync('cargo', ['metadata', '--offline', '--locked', '--format-version', '1',
    '--filter-platform', host, '--manifest-path', 'native/Cargo.toml'],
  { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true }));
  const desktop = graph.packages.find(p => p.name === 'noteboard-desktop');
  const nodes = new Map(graph.resolve.nodes.map(n => [n.id, n]));
  const linked = new Set([desktop.id]);
  for (const id of linked) {
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some(k => k.kind === null)) linked.add(dep.pkg);
    }
  }
  const vendor = join(root, 'native', 'vendor');
  const packages = graph.packages.filter(pkg => {
    if (!linked.has(pkg.id)) return false;
    const fromVendor = relative(vendor, pkg.manifest_path);
    return pkg.source || (!isAbsolute(fromVendor) && !fromVendor.startsWith('..' + sep));
  }).sort((a, b) => a.id.localeCompare(b.id, 'en'));
  const parts = await Promise.all(['pierre-vscode-icons.txt', 'lucide-icons.txt'].map(
    name => readFile(join(root, 'public', 'licenses', name), 'utf8'),
  ));
  for (const pkg of packages) parts.push(await packageNotices(pkg));
  const dir = join(runtime, 'licenses');
  await mkdir(dir, { recursive: true });
  await writeFile(join(dir, 'native-components.txt'), parts.join('\n--------------------\n\n'), 'utf8');
}
