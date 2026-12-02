// The release archive and its licenses travel together. The installed Python or
// browser runtime is never consulted when selecting a viewer DLL.
import { createHash, randomUUID } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { copyFile, cp, mkdir, mkdtemp, open, rename, rm } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { execFileSync } from 'node:child_process';

const build = '8193';
const archives = new Map([
  [0x8664, ['x64', '7af887b8d1644395b5b2f536c67e58c8901e6cd5d3ae78b6d1aa94e6cb92017f']],
  [0xaa64, ['arm64', 'dc7a249524db527c22bf31158e9ff02374396ed2da6783d85dae7073e92d198e']],
]);

async function machine(executable) {
  const fd = await open(executable);
  try {
    const header = Buffer.alloc(64), signature = Buffer.alloc(6);
    await fd.read(header, 0, header.length, 0);
    await fd.read(signature, 0, 6, header.readUInt32LE(0x3c));
    if (header.readUInt16LE(0) !== 0x5a4d || signature.readUInt32LE(0) !== 0x4550) {
      throw new Error('无法识别 Windows 可执行文件。');
    }
    return signature.readUInt16LE(4);
  } finally { await fd.close(); }
}

async function digest(path) {
  const hash = createHash('sha256');
  try {
    for await (const chunk of createReadStream(path)) hash.update(chunk);
  } catch (error) {
    if (error.code === 'ENOENT') return '';
    throw error;
  }
  return hash.digest('hex');
}

export async function stagePdfium(executable, directory, cache) {
  const chosen = archives.get(await machine(executable));
  if (!chosen) throw new Error('此 Windows 架构尚无经校验的 PDFium 发行包。');
  const [arch, sha] = chosen;
  const name = 'pdfium-win-' + arch + '.tgz';
  await mkdir(cache, { recursive: true });
  const archive = process.env.NOTEBOARD_PDFIUM_ARCHIVE || join(cache, build + '-' + name);
  if (await digest(archive) !== sha) {
    if (process.env.NOTEBOARD_PDFIUM_ARCHIVE) throw new Error('本地 PDFium 压缩包的 SHA-256 不匹配。');
    const temp = archive + '.' + randomUUID() + '.tmp';
    try {
      execFileSync('curl.exe', ['--fail', '--location', '--retry', '2', '--output', temp,
        'https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F' + build + '/' + name],
        { stdio: 'inherit', windowsHide: true });
      if (await digest(temp) !== sha) throw new Error('下载的 PDFium 压缩包校验失败。');
      await rename(temp, archive);
    } finally { await rm(temp, { force: true }); }
  }
  const temp = await mkdtemp(join(cache, 'extract-'));
  try {
    const tar = join(process.env.SystemRoot, 'System32', 'tar.exe');
    execFileSync(tar, ['-xzf', resolve(archive), '-C', resolve(temp), 'bin/pdfium.dll', 'LICENSE', 'licenses', 'VERSION'],
      { stdio: 'inherit', windowsHide: true });
    const licenses = join(directory,'licenses','pdfium');
    await mkdir(licenses, {recursive: true});
    await cp(join(temp,'licenses'), join(licenses,'third-party'), { recursive: true });
    await copyFile(join(temp,'LICENSE'), join(licenses,'LICENSE'));
    await copyFile(join(temp,'VERSION'), join(licenses,'VERSION'));
    const out = join(directory,'pdfium.dll');
    if (await digest(out) !== await digest(join(temp,'bin','pdfium.dll'))) {
      const staged = out + '.' + randomUUID() + '.tmp';
      try {
        await copyFile(join(temp,'bin','pdfium.dll'), staged);
        await rename(staged,out);
      } finally { await rm(staged, {force:true}); }
    }
  } finally { await rm(temp, { recursive:true, force:true }); }
}
