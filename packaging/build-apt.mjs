// Makes the APT repository from Debian packages: node packaging/build-apt.mjs <folder with the .deb files>
// Signs with the only secret key of the GnuPG home (GNUPGHOME). Only Node built-ins.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';
import { here, out } from './notices.mjs';

const url = 'https://apt.fakt-utils.com';
const name = 'fakt-utils';
/** Users have this word in their settings. A stable version gets a suite of its own beside it. */
const suite = 'preview';

if (!process.argv[2]) throw Error('Name the folder with the .deb files');
const from = resolve(process.argv[2]);
const site = join(out, 'apt');
const dist = join(site, 'dists', suite);
const run = (command, ...args) => execFileSync(command, args, { encoding: 'utf8' });
const sha256 = data => createHash('sha256').update(data).digest('hex');

const keys = run('gpg', '--batch', '--with-colons', '--list-secret-keys').split('\n').map(line => line.split(':'));
if (keys.filter(([type]) => type === 'sec').length !== 1) throw Error('Expected one secret key in the GnuPG home');
const key = keys.find(([type]) => type === 'fpr')[9];

rmSync(site, { recursive: true, force: true });
mkdirSync(join(site, 'pool'), { recursive: true });

const packages = {};
const seen = new Set();
for (const file of readdirSync(from).filter(file => file.endsWith('.deb')).sort()) {
    const path = join(from, file);
    const control = run('dpkg-deb', '--field', path).trim();
    const field = wanted => new RegExp('^' + wanted + ': (.+)$', 'm').exec(control)?.[1];
    const [version, arch] = [field('Version'), field('Architecture')];
    if (field('Package') === 'fakt-utils-editor') {
        console.log(file + ' has the former package name: left out');
        continue;
    }
    if (field('Package') !== name || !version || !arch) throw Error(file + ' is not a package of ' + name);
    if (seen.has(version + arch)) throw Error('Two packages for ' + arch + ' have the version ' + version);
    seen.add(version + arch);
    const data = readFileSync(path);
    copyFileSync(path, join(site, 'pool', file));
    (packages[arch] ??= []).push(control + '\nFilename: pool/' + file + '\nSize: ' + data.length + '\nSHA256: ' + sha256(data) + '\n');
    console.log(version + ' ' + arch);
}
const archs = Object.keys(packages).sort();
if (!archs.length) throw Error('No package of ' + name + ' in ' + from);

const sums = [];
for (const arch of archs) {
    const folder = 'main/binary-' + arch;
    // Also under its checksum, so that an index cached on the way never meets a Release file of another time.
    const byHash = join(dist, folder, 'by-hash/SHA256');
    mkdirSync(byHash, { recursive: true });
    const index = Buffer.from(packages[arch].join('\n'));
    for (const [file, data] of [['Packages', index], ['Packages.gz', gzipSync(index, { level: 9 })]]) {
        writeFileSync(join(dist, folder, file), data);
        writeFileSync(join(byHash, sha256(data)), data);
        sums.push(' ' + sha256(data) + ' ' + data.length + ' ' + folder + '/' + file);
    }
}

const release = join(dist, 'Release');
writeFileSync(release, [
    'Origin: Fakt-utils',
    'Label: Fakt-utils',
    'Suite: ' + suite,
    'Codename: ' + suite,
    'Date: ' + new Date().toUTCString().replace('GMT', 'UTC'),
    'Architectures: ' + archs.join(' '),
    'Components: main',
    'Description: Fakt-utils electronic invoice editor',
    'Acquire-By-Hash: yes',
    'SHA256:',
    ...sums,
].join('\n') + '\n');
const sign = (how, file) => run('gpg', '--batch', '--yes', '--local-user', key, '--digest-algo', 'SHA512', '--armor',
    '--output', join(dist, file), how, release);
sign('--clear-sign', 'InRelease');
sign('--detach-sign', 'Release.gpg');

// One file tells apt the address and the key. apt 2.4 (Ubuntu 22.04, Debian 12) and newer take the key inside it.
const publicKey = run('gpg', '--batch', '--armor', '--export', key).replaceAll('\r', '').trim();
writeFileSync(join(site, 'fakt-utils.sources'), [
    'Types: deb',
    'URIs: ' + url,
    'Suites: ' + suite,
    'Components: main',
    'Architectures: ' + archs.join(' '),
    'Signed-By:',
    ...publicKey.split('\n').map(line => ' ' + (line || '.')),
].join('\n') + '\n');
writeFileSync(join(site, 'index.html'), readFileSync(join(here, 'apt-index.html'), 'utf8').replace('{key}', key.replace(/.{4}(?=.)/g, '$& ')));
console.log(site + '\nSigned by ' + key);
