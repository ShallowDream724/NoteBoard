import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startVitest } from 'vitest/node';

const repo = fileURLToPath(new URL('../../../../', import.meta.url));
const temp = mkdtempSync(join(tmpdir(), 'noteboard-codec-'));
process.env.NOTEBOARD_CODEC_PROBE_OUTPUT = join(temp, 'edited.nb');
process.env.NOTEBOARD_ANNOTATION_PROBE_OUTPUT = join(temp, 'annotated.nb');
process.env.NOTEBOARD_TABLE_PROBE_OUTPUT = join(temp, 'table.md');
process.env.NOTEBOARD_COMPACT_TABLE_PROBE_OUTPUT = join(temp, 'compact-table.nb');
try {
  const result = spawnSync('cargo', ['test', '--manifest-path', 'native/Cargo.toml', '-p', 'noteboard-document',
    '--tests'],
  { cwd: repo, env: process.env, stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error('Rust fixture generation failed.');
  const suite = 'native/crates/document/tests/legacy-reader.test.ts';
  const run = await startVitest('test', [suite], { root: repo, include: [suite], run: true, watch: false });
  if (!run) throw new Error('Unable to start the legacy editor test.');
  try {
    const files = run.state.getFiles();
    if (files.length !== 1 || files[0].result?.state !== 'pass') process.exitCode = 1;
  } finally {
    await run.close();
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
