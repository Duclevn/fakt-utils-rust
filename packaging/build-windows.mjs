import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { basename, delimiter, join, resolve } from 'node:path';
import { here, notices, out, root } from './notices.mjs';

const workspace = resolve(process.argv[2] ?? root);
const release = join(workspace, 'target/release');
const assets = join(here, 'assets');
const app = 'fakt-utils.exe';
// Runs commands from a shell: see crates/fakt-slint/src/bin/console.rs.
const command = 'fakt-utils.com';
const exe = readFileSync(join(release, app));
const pe = exe.readUInt32LE(0x3c);
if (exe.readUInt16LE(0) !== 0x5a4d || exe.readUInt32LE(pe) !== 0x4550 ||
    exe.readUInt16LE(pe + 4) !== 0x8664) throw Error('Expected an x64 Windows executable');

// A clean Windows does not have it, and setup does not bring it: .cargo/config.toml links it in.
if (/vcruntime\d+\.dll/i.test(exe.toString('latin1'))) throw Error('The executable needs the Visual C++ runtime: build it from the repository root');

// The drive feature gives this otherwise GUI-only binary a console subsystem.
const checkOnly = exe.readUInt16LE(pe + 24 + 68) !== 2;
if (checkOnly) console.warn('Console/test payload. Compiling a non-installable check build.');
const { version, file, source } = notices('x86_64-pc-windows-msvc', workspace);
// Snapshot the exact bytes inspected above, even if a concurrent build finishes.
writeFileSync(join(out, app), exe);
copyFileSync(join(release, 'fakt-utils-console.exe'), join(out, command));
// The complete Windows payload. Add e.g. join(release, 'pdfium.dll') here.
// Retain removed names in retired so upgrades can clean them up.
const files = [
    join(out, app),
    join(out, command),
    join(assets, 'Fakt-utils.ico'),
    join(assets, 'LICENSE'),
    join(assets, 'NOTICE'),
    file,
    source,
];
const retired = ['fakt-utils-editor.exe', 'fakt-utils-editor.com'];

const include = ['!define APP "' + app + '"', '!macro InstallFiles'];
let size = 0;
for (const source of files) {
    const name = basename(source);
    size += statSync(source).size;
    include.push('  File "/oname=' + name + '" "' + source.replaceAll('$', () => '$$') + '"');
}
include.push('!macroend', '!define SIZE_KB ' + Math.ceil(size / 1024), '!macro RemoveFiles');
for (const source of files) include.push('  Delete "$INSTDIR\\' + basename(source) + '"');
include.push('!macroend', '!macro RemoveRetired');
for (const name of retired) include.push('  Delete "$INSTDIR\\' + name + '"');
include.push('!macroend');
writeFileSync(join(out, 'payload.nsh'), '\uFEFF' + include.join('\n') + '\n');

const places = [
    ...(process.env.PATH ?? '').split(delimiter),
    join(process.env['ProgramFiles(x86)'] ?? '', 'NSIS'),
    join(process.env.LOCALAPPDATA ?? '', 'tauri/NSIS'),
];
const compiler = process.env.MAKENSIS ??
    places.filter(Boolean).map(dir => join(dir, 'makensis.exe')).find(file => existsSync(file));
if (!compiler) throw Error('NSIS is missing: install it, or name makensis.exe in MAKENSIS');
execFileSync(compiler, ['/V3', '/WX', ...(checkOnly ? ['/DCHECK_ONLY'] : []), '/DVERSION=' + version,
    '/DVERSIONINFO=' + version.split(/[-+]/)[0] + '.0', 'installer.nsi'],
    { cwd: here, stdio: 'inherit' });
