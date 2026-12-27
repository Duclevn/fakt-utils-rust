// Run directly or call from the two package builders. Only Node built-ins.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(import.meta.url);
export const here = dirname(script);
export const root = dirname(here);
export const out = join(here, 'out');
/** The source of the part under the Mozilla Public License, which has to reach whoever gets the program. */
const source = 'verapdf-source.tar.gz';
const royalty = 'LicenseRef-Slint-Royalty-free-2.0';

function cargo(workspace, ...args) {
    return execFileSync('cargo', [...args, '--offline', '--locked', '--color', 'never'], {
        cwd: workspace, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
        env: { ...process.env, CARGO_TARGET_DIR: join(out, 'metadata') },
    });
}

function read(path) {
    return readFileSync(path, 'utf8').replace(/\r\n?/g, '\n').trim();
}

function dependencies(target, workspace) {
    const meta = JSON.parse(cargo(workspace, 'metadata', '--format-version', '1', '--filter-platform', target));
    // Metadata can unify features across the workspace. Ask Cargo which normal
    // edges are active for this binary alone, excluding host tools and tests.
    const tree = cargo(workspace, 'tree', '-p', 'fakt-slint', '--target', target,
        '--edges', 'normal,no-proc-macro', '--prefix', 'none', '--format', '{p}');
    const ids = new Set(tree.trim().split(/\r?\n/).map(line => line.split(' ', 2).join(' ')));
    return [...ids].sort().map(id => {
        const matches = meta.packages.filter(p => p.name + ' v' + p.version === id);
        if (matches.length !== 1) throw Error('Missing or ambiguous package ' + id);
        return matches[0];
    });
}

function licenceFiles(pkg) {
    const dir = dirname(pkg.manifest_path);
    const files = new Set();
    if (pkg.license_file) files.add(resolve(dir, pkg.license_file));
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const assets = entry.name === 'assets' && entry.isDirectory();
        if (!assets && !/^(licen[cs]e|copying|notice|copyright)/i.test(entry.name)) continue;
        const path = join(dir, entry.name);
        if (entry.isFile()) files.add(path);
        if (entry.isDirectory()) {
            for (const child of readdirSync(path, { withFileTypes: true })) {
                // e.g. Hayro's Foxit fonts, Adobe character maps and colour profiles
                if (assets && !/licen[cs]e|copyright|notice|ofl\.txt/i.test(child.name)) continue;
                if (child.isFile()) files.add(join(path, child.name));
            }
        }
    }
    return [...files].sort();
}

export function notices(target, workspace = root) {
    if (!/^[a-z0-9_]+(-[a-z0-9_]+)+$/i.test(target)) throw Error('Expected a Rust target triple');
    const packages = dependencies(target, workspace);
    const find = name => packages.find(p => p.name === name);
    const version = find('fakt-core').version;
    if (!find('slint').license.includes(royalty)) throw Error('Review Slint licence selection');
    const sections = [
        'Fakt-utils ' + version + ' — third-party notices (' + target + ')',
        'Made with Slint — https://slint.dev\n' +
        'This desktop application uses Slint under the Slint Royalty-free 2.0 licence.\n' +
        'Keep the Made with Slint widget in Help > About when redistributing this application.',
        read(join(dirname(find('slint').manifest_path), 'LICENSES', royalty + '.md')),
        'Cascadia Mono Regular\n' + read(join(workspace, 'crates/fakt-slint/fonts/CascadiaMono-LICENSE.txt')),
        read(join(workspace, 'crates/fakt-core/data/fonts/OFL.txt')),
        'Ports of Philip Helger’s libraries and bundled validation data (Apache-2.0)\n' +
        read(join(workspace, 'port-java-to-rust/UPSTREAM.toml')).replace(/^#.*\n/gm, ''),
        read(join(workspace, 'port-java-to-rust/helger-phive-rules/NOTICE')),
        read(join(workspace, 'port-java-to-rust/helger-phive-rules/EUPL-1.2.txt')),
        'PDF/A validation, ported from veraPDF (https://github.com/veraPDF)\n' +
        'Copyright (c) veraPDF Consortium. Under the Mozilla Public License 2.0 below. Its source code is in\n' +
        source + ', which comes with this application.\n\n' + read(join(workspace, 'port-java-to-rust/verapdf/LICENSE')),
        'Rust dependencies\nLicence expressions are as declared by each crate. Brackets refer to texts below.',
    ];
    const texts = new Map();
    // Slint's software renderer is a changed copy in vendor/, and so without a source.
    const crates = packages.filter(p => p.source || p.license?.includes(royalty));
    for (const pkg of crates) {
        const slint = pkg.license?.includes(royalty);
        const files = slint ? [] : licenceFiles(pkg);
        const lines = [pkg.name + ' ' + pkg.version + ' — ' + (pkg.license ?? pkg.license_file)];
        if (pkg.authors.length) lines.push(pkg.authors.join(', '));
        lines.push(pkg.repository ?? 'https://crates.io/crates/' + pkg.name);
        // Some published archives omit their licence files.
        if (slint) {
            lines.push('Slint Royalty-free 2.0 (above)' + (pkg.source ? '' : ', changed for this application'));
        } else if (!files.length && pkg.license?.includes('Apache-2.0')) {
            lines.push('Apache-2.0 (see the accompanying LICENSE)');
        } else {
            if (!files.length && pkg.name === 'alloc-stdlib' && pkg.license === 'BSD-3-Clause') {
                // Same Dropbox repository, same BSD-3-Clause licence.
                files.push(join(dirname(find('alloc-no-stdlib').manifest_path), 'LICENSE'));
            }
            if (!files.length && pkg.name === 'clipboard-win' && pkg.license === 'BSL-1.0') {
                files.push(join(dirname(find('error-code').manifest_path), 'LICENSE'));
            }
            if (!files.length && ['taffy', 'dispatch'].includes(pkg.name) && pkg.license === 'MIT') {
                files.push(join(here, 'assets', pkg.name + '-' + pkg.version + '-LICENSE'));
            }
            if (!files.length && pkg.license === 'MIT' && pkg.repository === 'https://github.com/madsmtm/objc2') {
                files.push(join(here, 'assets', 'objc2-LICENSE'));
            }
            if (!files.length) throw Error('Review missing licence for ' + pkg.name);
            for (const file of files) {
                const text = read(file);
                if (!text) throw Error('Empty licence file ' + file);
                if (!texts.has(text)) texts.set(text, texts.size + 1);
                lines.push('[' + texts.get(text) + ']');
            }
        }
        sections.push(lines.join('\n'));
    }
    for (const [text, number] of texts) sections.push('[' + number + ']\n' + text);
    const dir = join(out, target);
    mkdirSync(dir, { recursive: true });
    const file = join(dir, 'THIRD-PARTY-NOTICES.txt');
    writeFileSync(file, sections.join('\n\n') + '\n');
    const archive = execFileSync('tar', ['-czf', '-', ...['Cargo.toml', 'LICENSE', 'README.md', 'data', 'src', 'tools'].map(f => 'verapdf/' + f)],
        { cwd: join(workspace, 'port-java-to-rust'), maxBuffer: 64 * 1024 * 1024 });
    writeFileSync(join(dir, source), archive);
    console.log(crates.length + ' external crates → ' + file);
    return { version, file, source: join(dir, source) };
}

if (resolve(process.argv[1]) === script) {
    const target = process.argv[2] ?? execFileSync('rustc', ['-vV'], { encoding: 'utf8' })
        .match(/^host: (\S+)/m)[1];
    notices(target);
}
