// Inspect the actual NSIS payload without launching the installer or touching the registry.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, existsSync } from 'node:fs';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [installer, runtime] = process.argv.slice(2);
if (!installer || !runtime) throw new Error('Usage: verify-native-installer.mjs <installer.exe> <runtime directory>');

const bundled = new Map([
  ['noteboard.exe', 'noteboard-cpui.exe'],
  ['noteboard-web.exe', 'noteboard.exe'],
  ['pdfium.dll', 'pdfium.dll'],
  ['licenses/native-components.txt', 'licenses/native-components.txt'],
  ['licenses/pdfium/VERSION', 'licenses/pdfium/VERSION'],
]);

async function digest(path) {
  const sum = createHash('sha256');
  for await (const chunk of createReadStream(path)) sum.update(chunk);
  return sum.digest('hex');
}
const directory = await mkdtemp(join(tmpdir(), 'noteboard-installer-check-'));
try {
  const installed = join(process.env.ProgramFiles || '', '7-Zip', '7z.exe');
  const sevenZip = existsSync(installed) ? installed : '7z';
  const extraction = spawnSync(sevenZip, ['x', '-y', '-bso0', '-o' + directory, resolve(installer),
    ...Array.from(bundled.keys(), name => name.replaceAll('/', '\\'))],
    { stdio: 'inherit', windowsHide: true });
  if (extraction.error) throw extraction.error;
  if (extraction.status !== 0) throw new Error('NSIS payload extraction failed.');
  const hashes = new Map();
  for (const [name, original] of bundled) {
    const [actual, expected] = await Promise.all([digest(join(directory, name)), digest(join(runtime, original))]);
    if (actual !== expected) throw new Error('Unexpected installer payload: ' + name);
    hashes.set(name, actual);
  }
  if (hashes.get('noteboard.exe') === hashes.get('noteboard-web.exe')) {
    throw new Error('Desktop executable and specialty host are identical.');
  }
  console.log('Verified the installed desktop executable, specialty host and PDF runtime.');
} finally {
  await rm(directory, { recursive: true, force: true });
}
