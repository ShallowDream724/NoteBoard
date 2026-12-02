// Preserve the installed executable name, file associations and upgrade identity.
// Bundle an isolated copy so the web build and an already running candidate survive.
import { copyFile, mkdir, readdir } from 'node:fs/promises';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { stageNativeNotices } from './stage-native-notices.mjs';

export async function bundleNative(root, desktop, companion, debug) {
  const runtime = dirname(desktop);
  const target = join(dirname(runtime), 'installer');
  const profile = join(target, debug ? 'debug' : 'release');
  await mkdir(profile, { recursive: true });
  await copyFile(desktop, join(profile, 'noteboard.exe'));
  const resources = {};
  // Paths in tauri.conf.json are resolved from src-tauri.
  const resource = (input, dest) => {
    resources[relative(join(root,'src-tauri'),input).replaceAll('\\','/')] = dest;
  };
  resource(companion, 'noteboard-web.exe');
  resource(join(runtime,'pdfium.dll'), 'pdfium.dll');
  await stageNativeNotices(root, runtime);
  resource(join(runtime, 'licenses', 'native-components.txt'), 'licenses/native-components.txt');
  const licenseDir = join(runtime,'licenses','pdfium');
  for (const file of await readdir(licenseDir,{recursive:true,withFileTypes:true})) {
    if (!file.isFile()) continue;
    const path = join(file.parentPath,file.name);
    resource(path, relative(runtime,path).replaceAll('\\','/'));
  }
  const config = JSON.stringify({bundle:{resources}});
  const args = ['scripts/run-tauri.mjs','bundle','--ci','--bundles','nsis','--config',config];
  if (debug) args.push('--debug');
  const processResult = spawnSync(process.execPath,args,
    {cwd:root,env:{...process.env,CARGO_TARGET_DIR:target},stdio:'inherit',windowsHide:true});
  if (processResult.error) throw processResult.error;
  if (processResult.status !== 0) throw new Error('无法生成原生桌面安装包。');
  const destination = resolve(profile,'bundle','nsis');
  const names = await readdir(destination);
  if (!names.some(name => basename(name).endsWith('-setup.exe'))) throw new Error('未找到预期安装包。');
  console.log(destination);
}
