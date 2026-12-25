import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { here, notices, out, root } from './notices.mjs';

if (process.platform !== 'darwin') throw Error('Build on macOS');
const app = 'fakt-utils-editor';
const workspace = resolve(process.argv[2] ?? root);
const binary = join(workspace, 'target/release', app);
if (existsSync(binary + '.d') && readFileSync(binary + '.d', 'utf8').includes('fakt-slint/src/drive.rs')) {
    throw Error('Rebuild fakt-slint without the drive feature');
}
const run = (command, ...args) => execFileSync(command, args, { encoding: 'utf8' }).trim();
if (run('lipo', '-archs', binary) !== 'arm64') throw Error('Expected an Apple Silicon executable');
// The oldest macOS it runs on is the one it was linked for.
const least = /minos (\S+)/.exec(run('vtool', '-show-build', binary))?.[1];
if (!least) throw Error('Cannot tell which macOS the executable needs');
const { version, file, source } = notices('aarch64-apple-darwin', workspace);
const [number, stage] = version.split('-');

const info = {
    CFBundleDevelopmentRegion: 'en',
    CFBundleDisplayName: 'Fakt-utils',
    CFBundleExecutable: app,
    CFBundleIconFile: 'Fakt-utils',
    CFBundleIdentifier: 'uk.ducle.fakt-utils',
    CFBundleInfoDictionaryVersion: '6.0',
    CFBundleName: 'Fakt-utils',
    CFBundlePackageType: 'APPL',
    CFBundleShortVersionString: number,
    CFBundleVersion: number,
    CFBundleGetInfoString: 'Fakt-utils R' + version,
    LSApplicationCategoryType: 'public.app-category.business',
    LSMinimumSystemVersion: least,
    NSHumanReadableCopyright: 'Copyright Le Minh Duc',
};
const plist = '<?xml version="1.0" encoding="UTF-8"?>\n' +
    '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n' +
    '<plist version="1.0">\n<dict>\n' +
    Object.entries(info).map(([key, value]) => '    <key>' + key + '</key>\n    <string>' + value + '</string>\n').join('') +
    '    <key>NSHighResolutionCapable</key>\n    <true/>\n</dict>\n</plist>\n';

const assets = join(here, 'assets');
const dmg = join(out, 'Rust-fakt-utils-R' + version + '-macos-arm64.dmg');
const stageDir = mkdtempSync(join(out, 'macos-'));
try {
    const bundle = join(stageDir, 'Fakt-utils.app');
    const contents = join(bundle, 'Contents');
    mkdirSync(join(contents, 'MacOS'), { recursive: true });
    mkdirSync(join(contents, 'Resources'));
    writeFileSync(join(contents, 'Info.plist'), plist);
    copyFileSync(binary, join(contents, 'MacOS', app));
    chmodSync(join(contents, 'MacOS', app), 0o755);
    for (const path of [join(assets, 'Fakt-utils.icns'), join(assets, 'LICENSE'), join(assets, 'NOTICE'), file, source]) {
        copyFileSync(path, join(contents, 'Resources', basename(path)));
    }
    // Signed for itself only, which Apple Silicon asks of every program. A name takes an Apple developer account.
    run('codesign', '--force', '--sign', '-', bundle);
    run('codesign', '--verify', '--strict', bundle);
    symlinkSync('/Applications', join(stageDir, 'Applications'));
    run('hdiutil', 'create', '-volname', 'Fakt-utils ' + number + (stage ? ' ' + stage : ''), '-srcfolder', stageDir, '-fs', 'HFS+',
        '-format', 'UDZO', '-ov', dmg);
    console.log(dmg);
} finally {
    rmSync(stageDir, { recursive: true, force: true });
}
