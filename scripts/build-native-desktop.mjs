// Stage both local candidate executables. Only the specialty host needs the web assets.
import { spawnSync } from 'node:child_process';
import { copyFile, rename, rm } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { stagePdfium } from './stage-native-pdfium.mjs';
import { bundleNative } from './bundle-native-desktop.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const debug = process.argv.includes('--debug');
const profile = debug ? 'debug' : 'release';
const extension = process.platform === 'win32' ? '.exe' : '';

function run(executable, args, capture = false) {
  const child = spawnSync(executable, args, {
    cwd: root,
    encoding: 'utf8',
    stdio: capture ? ['ignore', 'pipe', 'inherit'] : 'inherit',
  });
  if (child.error) throw child.error;
  if (child.status !== 0) process.exit(child.status ?? 1);
  return child.stdout;
}

function target(manifest) {
  return JSON.parse(run('cargo', [
    'metadata', '--locked', '--no-deps', '--format-version', '1', '--manifest-path', manifest,
  ], true)).target_directory;
}

// The web build uses only locally installed tools. Running the package script through
// npm also works when a host-provided pnpm would try to reinstall node_modules.
run(process.execPath, [
  'scripts/run-tauri.mjs', 'build', '--no-bundle',
  '--config', JSON.stringify({ build: { beforeBuildCommand: 'npm run build' } }),
  ...(debug ? ['--debug'] : []),
]);
run('cargo', [
  'build', '--locked', '--manifest-path', 'native/Cargo.toml', '-p', 'noteboard-desktop',
  ...(debug ? [] : ['--release']),
]);
const source = join(target('src-tauri/Cargo.toml'), profile, 'noteboard' + extension);
const destination = join(target('native/Cargo.toml'), profile, 'noteboard' + extension);
if (source !== destination) {
  const tmp = destination + '.' + process.pid + '.tmp';
  try {
    await copyFile(source, tmp);
    await rename(tmp, destination);
  } finally {
    await rm(tmp, { force: true });
  }
}
const desktop = join(dirname(destination), 'noteboard-cpui' + extension);
if (process.platform === 'win32') {
  await stagePdfium(desktop, dirname(destination), join(target('native/Cargo.toml'), 'pdfium-cache'));
  if (process.argv.includes('--bundle')) await bundleNative(root, desktop, destination, debug);
}
console.log(desktop);
