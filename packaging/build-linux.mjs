import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { here, notices, out, root } from './notices.mjs';

if (process.platform !== 'linux') throw Error('Build on Linux');
const app = 'fakt-utils-editor';
/** What `apt install` is told. Up to R2.5.1-Alpha2 the package had the name of the program. */
const debName = 'fakt-utils';
const workspace = resolve(process.argv[2] ?? root);
const release = join(workspace, 'target/release');
const binary = join(release, app);
const elf = readFileSync(binary);
if (existsSync(binary + '.d') && readFileSync(binary + '.d', 'utf8').includes('fakt-slint/src/drive.rs')) {
    throw Error('Rebuild fakt-slint without the drive feature');
}
const arch = { 62: 'amd64', 183: 'arm64' }[elf.readUInt16LE(18)];
if (elf.readUInt32BE(0) !== 0x7f454c46 || elf[4] !== 2 || elf[5] !== 1 || !arch) {
    throw Error('Expected a little-endian amd64 or arm64 Linux ELF executable');
}
const target = (arch === 'amd64' ? 'x86_64' : 'aarch64') + '-unknown-linux-gnu';
const { version, file, source } = notices(target, workspace);
// A Debian prerelease must sort before the corresponding stable release.
const debVersion = version.replace(/-([^+]*)/, (_, pre) => '~' + pre.replaceAll('-', '.'));
const base = 'Rust-fakt-utils-R' + version + '-linux-' + (arch === 'amd64' ? 'x64' : arch);
const deb = join(out, base + '.deb');
const tar = join(out, base + '.tar.gz');
const assets = join(here, 'assets');
const docs = 'share/doc/' + debName;
const files = [
    [binary, 'bin/' + app, 0o755],
    [join(here, app + '.desktop'), 'share/applications/' + app + '.desktop'],
    [join(assets, 'LICENSE'), docs + '/LICENSE'],
    [join(assets, 'NOTICE'), docs + '/NOTICE'],
    [file, docs + '/THIRD-PARTY-NOTICES.txt'],
    [source, docs + '/verapdf-source.tar.gz'],
];
for (const size of ['128x128', '256x256']) {
    files.push([join(assets, size + '.png'), 'share/icons/hicolor/' + size + '/apps/' + app + '.png']);
}

// The binary runs with the glibc it was linked to, or a newer one.
const glibc = [...elf.toString('latin1').matchAll(/GLIBC_2\.(\d+)/g)].reduce((most, [, minor]) => Math.max(most, minor), 0);
if (!glibc) throw Error('Cannot tell which glibc the executable needs');

const control = [
    'Package: ' + debName,
    'Version: ' + debVersion,
    'Architecture: ' + arch,
    'Section: office',
    'Priority: optional',
    'Maintainer: Fakt-utils',
    'Depends: libc6 (>= 2.' + glibc + '), libgcc-s1, libdbus-1-3, libfontconfig1, libxkbcommon0, libwayland-client0, libx11-6, libx11-xcb1, libxcb1, libxkbcommon-x11-0, libxcursor1, libxi6',
    'Recommends: xdg-desktop-portal | zenity',
    // Takes the place of the package under its former name.
    'Conflicts: ' + app,
    'Replaces: ' + app,
    'Description: Fakt-utils electronic invoice editor',
    ' Open, check and edit electronic invoices locally.',
].join('\n') + '\n';

process.umask(0o022);
const stage = mkdtempSync(join(out, 'linux-'));
try {
    chmodSync(stage, 0o755);
    for (const [source, relative, mode = 0o644] of files) {
        const dest = join(stage, 'usr', relative);
        mkdirSync(dirname(dest), { recursive: true });
        if (source === binary) writeFileSync(dest, elf);
        else copyFileSync(source, dest);
        chmodSync(dest, mode);
    }
    // Both formats share a prefix tree. Keep DEBIAN out of the archive.
    mkdirSync(join(stage, 'DEBIAN'));
    writeFileSync(join(stage, 'DEBIAN/control'), control);
    execFileSync('dpkg-deb', ['--root-owner-group', '--build', stage, deb], { stdio: 'inherit' });
    execFileSync('tar', ['--owner=0', '--group=0', '--numeric-owner', '--transform=s,^usr,' + base + ',',
        '-czf', tar, '-C', stage, 'usr'], { stdio: 'inherit' });
    console.log(tar);
} finally {
    rmSync(stage, { recursive: true, force: true });
}
