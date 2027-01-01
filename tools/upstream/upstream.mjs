#!/usr/bin/env node
/** Follows the Java libraries (and the Java app) that the Rust code is ported from. See docs/UPSTREAM.md.
 *
 *   node tools/upstream/upstream.mjs status              what has a newer release
 *   node tools/upstream/upstream.mjs diff LIB [VERSION]  what changed in its Java code, and which Rust files that means
 *   node tools/upstream/upstream.mjs java [LIB=VERSION]  builds the Java app with those versions, to compare with
 *   node tools/upstream/upstream.mjs data [--check]      makes the tables and files taken over from Java again
 *   node tools/upstream/upstream.mjs classes             whether classes.tsv places every Java class
 *   node tools/upstream/upstream.mjs verify [--record]  data --check, then every comparison with Java; --record keeps
 *                                                      Java's new answers as what the Rust tests expect
 *
 * Needs Node 24, a JDK 25 (JAVA_HOME), git and Python 3; `java` also the sources of the Java app (PARITY_JAVA, by
 * default ../Fakt-utils-release). Works in target/upstream and changes the repository only in `data`.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
process.chdir(path.join(here, '../..'));
const PORT = 'port-java-to-rust/';
const WORK = 'target/upstream/';
const APP = process.env.PARITY_JAVA || '../Fakt-utils-release';
const ORACLE = path.resolve(WORK, 'java');
const CLI = ORACLE + '/fakt-utils-cli.jar', DESKTOP = ORACLE + '/fakt-utils-desktop.jar';
const CENTRAL = 'https://repo1.maven.org/maven2/';
const windows = process.platform === 'win32';

const text = p => fs.readFileSync(p, 'utf8').replace(/^\uFEFF/, '').replaceAll('\r\n', '\n');
const say = s => console.log(s);
class Stop extends Error {}
const stop = s => { throw new Stop(s); };

function run(cmd, args, options = {}) {
    const r = spawnSync(cmd, args, { encoding: 'utf8', maxBuffer: 1 << 28, windowsHide: true, ...options });
    if (r.error) stop(`${cmd}: ${r.error.message}`);
    if (r.status !== 0 && !options.any) stop(`${cmd} ${args.slice(0, 4).join(' ')} ended with ${r.status}\n${(r.stdout || '').slice(-4000)}${(r.stderr || '').slice(-4000)}`);
    return r.stdout;
}
const jdk = tool => process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, 'bin', tool) : tool;
const python = windows ? 'python' : 'python3';
export function cargo() {
    const exe = 'cargo' + (windows ? '.exe' : ''), home = os.homedir(), chains = home + '/.rustup/toolchains/';
    const near = [home + '/.cargo/bin/', ...(fs.existsSync(chains) ? fs.readdirSync(chains).map(c => chains + c + '/bin/') : [])];
    return process.env.CARGO || near.map(d => d + exe).find(f => fs.existsSync(f)) || exe;
}

/** The part of TOML that UPSTREAM.toml uses: tables, strings and arrays of strings. */
export function parse(source) {
    const libraries = {};
    let table;
    const flat = source.replace(/^\s*#.*$/gm, '').replace(/\[\s*\n([^\]]*)\]/g, (_, inner) => '[' + inner.replace(/\s*\n\s*/g, ' ') + ']');
    for (const line of flat.split('\n').map(l => l.trim()).filter(Boolean)) {
        const head = line.match(/^\[([\w-]+)\]$/), pair = line.match(/^(\w+)\s*=\s*(.+)$/);
        if (head) table = libraries[head[1]] = { name: head[1] };
        else if (pair && table) table[pair[1]] = JSON.parse(pair[2].replace(/,\s*\]$/, ']'));
        else stop('UPSTREAM.toml: ' + line);
    }
    return libraries;
}
const libraries = parse(text(PORT + 'UPSTREAM.toml'));
const library = name => libraries[name] || stop(`No library "${name}". There are ${Object.keys(libraries).join(', ')}.`);

/** Oldest first: numbers by value, and a qualifier such as -beta before the release itself. */
export function compare(a, b) {
    const parts = v => v.split(/[.-]/).map(x => /^\d+$/.test(x) ? +x : x);
    const [x, y] = [parts(a), parts(b)];
    for (let i = 0; i < Math.max(x.length, y.length); i++) {
        const [p, q] = [x[i] ?? 0, y[i] ?? 0];
        if (p === q) continue;
        if (typeof p !== typeof q) return typeof p === 'number' ? 1 : -1;
        return p < q ? -1 : 1;
    }
    return 0;
}
const isRelease = v => /^\d+(\.\d+)*$/.test(v);

async function get(url, optional) {
    const r = await fetch(url, { redirect: 'follow', signal: AbortSignal.timeout(120_000) });
    if (r.status === 404 && optional) return null;
    if (!r.ok) stop(`${url}: ${r.status}`);
    return Buffer.from(await r.arrayBuffer());
}
const folder = ga => ga.replace(':', '/').replace(/^[^/]*/, g => g.replaceAll('.', '/'));

async function newest(lib) {
    if (lib.maven) {
        const meta = (await get(CENTRAL + folder(lib.maven[0]) + '/maven-metadata.xml')).toString();
        return [...meta.matchAll(/<version>([^<]+)<\/version>/g)].map(m => m[1]).filter(isRelease).sort(compare).at(-1);
    }
    if (lib.page) {
        const page = (await get(lib.page)).toString();
        return [...page.matchAll(/href="v(\d+\.\d+)\//g)].map(m => m[1]).sort(compare).at(-1);
    }
    if (lib.tag && fs.existsSync(APP + '/.git'))
        return run('git', ['-C', APP, 'tag', '--list', 'v*']).split('\n').map(t => t.trim().slice(1)).filter(isRelease).sort(compare).at(-1);
    return undefined;
}

async function status() {
    let behind = 0;
    const row = (...c) => say(c[0].padEnd(20) + c[1].padEnd(10) + c[2].padEnd(10) + c[3]);
    row('library', 'here', 'newest', 'what to do');
    const found = await Promise.all(Object.values(libraries).map(async lib => {
        try { return [lib, await newest(lib)]; } catch (e) { return [lib, null, e.message]; }
    }));
    for (const [lib, there, failure] of found) {
        let todo = '';
        if (failure) { todo = 'could not ask: ' + failure; behind++; }
        else if (there === undefined) todo = 'by hand: no list of releases to ask';
        else if (compare(there, lib.version) > 0) {
            if (lib.hold) todo = 'held back: ' + lib.hold;
            else if (lib.via) todo = `comes along with ${lib.via}`;
            else {
                behind++;
                todo = lib.kind.includes('code') ? `diff ${lib.name}, port what changed` : lib.kind.includes('data') ? `java ${lib.name}=${there}, then data` : `java ${lib.name}=${there}, then verify`;
            }
        }
        row(lib.name, lib.version, there ?? '?', todo);
    }
    say(behind ? `\n${behind} to look at. docs/UPSTREAM.md has the steps.` : '\nNothing newer to take over.');
    say('For the Rust crates: cargo update --dry-run --verbose');
    process.exitCode = behind ? 1 : 0;
}

// Java sources.

async function sources(ga, version) {
    const artifact = ga.split(':')[1], into = `${WORK}src/${artifact}/${version}`;
    if (fs.existsSync(into)) return into;
    const jar = await get(`${CENTRAL}${folder(ga)}/${version}/${artifact}-${version}-sources.jar`, true);
    if (!jar) return null;
    const part = into + '.part';
    fs.rmSync(part, { recursive: true, force: true });
    fs.mkdirSync(part, { recursive: true });
    fs.writeFileSync(part + '.jar', jar);
    run(jdk('jar'), ['xf', path.resolve(part + '.jar')], { cwd: part });
    fs.rmSync(part + '.jar');
    fs.renameSync(part, into);
    return into;
}
function files(root) {
    return fs.readdirSync(root, { recursive: true, withFileTypes: true }).filter(e => e.isFile())
        .map(e => path.relative(root, path.join(e.parentPath, e.name)).replaceAll('\\', '/'))
        .filter(f => !f.startsWith('META-INF/')).sort();
}

/** classes.tsv: library, class or pattern (* within a folder, ** across), Rust file or "-", what to know. */
export function places(source) {
    return source.split('\n').filter(l => l && !l.startsWith('#')).map(l => {
        const [lib, pattern, rust, note = ''] = l.split('\t');
        const expression = pattern.replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*\*|\*/g, m => m === '**' ? '.*' : '[^/]*');
        return { lib, pattern, rust, note, test: new RegExp('^' + expression + '$') };
    });
}
const map = () => places(text(PORT + 'classes.tsv'));
const placeOf = (rows, lib, file) => rows.find(r => r.lib === lib && r.test.test(file));

async function diff(name, version) {
    const lib = library(name);
    if (!lib.maven) stop(`${name} is not on Maven Central.` + (lib.tag ? ` Read it with: git -C ${APP} diff ${lib.tag}..vNEW -- facturx-core facturx-cli` : ''));
    version ||= await newest(lib);
    if (version === lib.version) return say(`${name} ${version} is what the Rust code matches.`);
    const rows = map(), out = `${WORK}${name}-${lib.version}-${version}.diff`;
    let whole = '', port = [], skip = [], unknown = [];
    for (const ga of lib.maven) {
        const [old, now] = [await sources(ga, lib.version), await sources(ga, version)];
        if (!old || !now) { unknown.push(`${ga}: no sources of ${old ? version : lib.version}`); continue; }
        const [a, b] = [new Set(files(old)), new Set(files(now))];
        for (const f of [...new Set([...a, ...b])].sort()) {
            const same = a.has(f) && b.has(f) && fs.readFileSync(`${old}/${f}`).equals(fs.readFileSync(`${now}/${f}`));
            if (same || /-version\.properties$/.test(f)) continue;
            const d = run('git', ['diff', '--no-index', '--ignore-space-at-eol', '--', a.has(f) ? `${old}/${f}` : '/dev/null', b.has(f) ? `${now}/${f}` : '/dev/null'], { any: true });
            if (!d) continue;
            whole += d;
            const plus = (d.match(/^\+(?!\+\+)/gm) || []).length, minus = (d.match(/^-(?!--)/gm) || []).length;
            const place = placeOf(rows, name, f), what = `${!a.has(f) ? 'new     ' : !b.has(f) ? 'removed ' : 'changed '} ${f}  +${plus} -${minus}`;
            if (!place) unknown.push(what);
            else if (place.rust === '-') skip.push(`${what}\n             not ported: ${place.note}`);
            else port.push(`${what}\n             -> ${place.rust}${place.note ? '  (' + place.note + ')' : ''}`);
        }
    }
    fs.mkdirSync(WORK, { recursive: true });
    fs.writeFileSync(out, whole);
    const part = (title, list) => list.length && say(`\n${title}\n` + list.map(l => '  ' + l).join('\n'));
    say(`${name} ${lib.version} -> ${version}`);
    part('To port:', port);
    part('Not placed yet: decide, and add a line to classes.tsv:', unknown);
    part('Changed, but not ported so far (does the reason still hold?):', skip);
    if (!whole) say('No change in the sources.');
    say(`\nThe whole difference: ${out}`);
    const data = lib.kind.includes('data') ? ', data' : '';
    say(`Then: set version = "${version}" in ${PORT}UPSTREAM.toml, java${data}, verify.`);
}

async function classes() {
    const rows = map();
    let missing = 0;
    const used = new Set();
    for (const lib of Object.values(libraries).filter(l => l.maven && l.kind.includes('code')))
        for (const ga of lib.maven) {
            const root = await sources(ga, lib.version);
            if (!root) { say(`${ga} ${lib.version}: no sources`); continue; }
            for (const f of files(root).filter(f => f.endsWith('.java'))) {
                const row = placeOf(rows, lib.name, f);
                if (row) used.add(row);
                else { missing++; say(`${lib.name}\t${f}`); }
            }
        }
    for (const r of rows) {
        if (!used.has(r)) { missing++; say(`classes.tsv: nothing is called ${r.lib} ${r.pattern}`); }
        if (r.rust !== '-') for (const f of r.rust.split(', ')) if (!fs.existsSync(f)) { missing++; say(`classes.tsv: no file ${f}`); }
    }
    say(missing ? `${missing} to put right in ${PORT}classes.tsv.` : `Every class has its place (${rows.length} lines).`);
    if (missing) process.exitCode = 1;
}

// The Java app with the wanted versions.

function versionsIn(jar) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'upstream-'));
    try {
        run(jdk('jar'), ['xf', jar, 'META-INF/maven'], { cwd: dir });
        const found = new Map();
        for (const f of fs.readdirSync(dir, { recursive: true }).filter(f => f.endsWith('pom.properties'))) {
            const p = Object.fromEntries(text(path.join(dir, f)).split('\n').filter(l => /^\w+=/.test(l)).map(l => l.split('=')));
            found.set(p.groupId + ':' + p.artifactId, p.version);
        }
        return found;
    } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}

function java(wanted) {
    const tag = library('java-app').tag, clone = ORACLE + '/app';
    if (!fs.existsSync(APP + '/.git')) stop(`The Java app is not at ${path.resolve(APP)}; set PARITY_JAVA.`);
    const versions = new Map(Object.values(libraries).filter(l => l.property).map(l => [l.name, l.version]));
    for (const w of wanted) {
        const [name, version] = w.split('=');
        if (!library(name).property || !version) stop(`${w}: give LIB=VERSION for a library with a property in UPSTREAM.toml.`);
        if (!/^[\w.-]+$/.test(version)) stop(`${version} is no version.`);
        versions.set(name, version);
    }
    fs.mkdirSync(ORACLE, { recursive: true });
    if (!fs.existsSync(clone)) run('git', ['clone', '--quiet', '--no-checkout', path.resolve(APP), clone]);
    run('git', ['-C', clone, 'fetch', '--quiet', '--tags', 'origin']);
    run('git', ['-C', clone, 'checkout', '--quiet', '--force', tag]);
    const set = [...versions].map(([n, v]) => `-D${library(n).property}=${v}`);
    say(`Building the Java app ${tag}${wanted.length ? ' with ' + wanted.join(', ') : ''} (some minutes) ...`);
    const args = ['-q', '-B', '-DskipTests', '-pl', 'facturx-cli,facturx-desktop', '-am', ...set, 'package'];
    const log = ORACLE + '/build.log';
    const options = { cwd: clone, encoding: 'utf8', maxBuffer: 1 << 28 };
    // A .cmd needs the shell, which wants one line; the arguments are versions out of UPSTREAM.toml.
    const r = windows ? spawnSync(`"${path.join(clone, 'mvnw.cmd')}" ${args.join(' ')}`, { ...options, shell: true }) : spawnSync('./mvnw', args, options);
    fs.writeFileSync(log, (r.stdout || '') + (r.stderr || ''));
    if (r.status !== 0) stop(`Maven ended with ${r.status}; see ${log}. A library that changed its Java API needs the Java app changed first.`);
    const app = library('java-app').version;
    fs.copyFileSync(`${clone}/facturx-cli/target/fakt-utils-cli-${app}.jar`, CLI);
    fs.copyFileSync(`${clone}/facturx-desktop/target/fakt-utils-${app}.jar`, DESKTOP);
    say(`Built ${CLI}`);
    inJar(new Map(wanted.map(w => w.split('='))));
}

/** What the jar really holds against UPSTREAM.toml: libraries that come along with others move on their own. */
function inJar(wanted = new Map()) {
    const found = versionsIn(CLI);
    let wrong = 0;
    for (const lib of Object.values(libraries).filter(l => l.maven))
        for (const ga of lib.maven) {
            const there = found.get(ga), here = wanted.get(lib.name) ?? lib.version;
            if (there && there !== here) { wrong++; say(`${ga} is ${there} in the Java app, ${here} in UPSTREAM.toml`); }
        }
    if (wrong) process.exitCode = 1;
    else say('The libraries in it are those of UPSTREAM.toml.');
    return wrong;
}

// What is taken over unchanged or as tables.

function data(check) {
    if (!fs.existsSync(CLI)) stop('Run `java` first.');
    const out = path.resolve(WORK, 'data'), jar = out + '/jar';
    fs.rmSync(out, { recursive: true, force: true });
    for (const d of [jar, out + '/classes', out + '/phlox']) fs.mkdirSync(d, { recursive: true });
    run(jdk('jar'), ['xf', CLI, 'external', 'schemas', 'ddd', 'fonts', 'com/facturxutils'], { cwd: jar });
    const cp = out + '/classes' + path.delimiter + CLI;
    const probes = [PORT + 'helger-phive-rules/tools/DumpRegistry.java', PORT + 'helger-peppol/tools/Dump.java', PORT + 'helger-peppol/tools/TrustStores.java', PORT + 'helger-phlox/tools/PhloxDump.java',
        PORT + 'verapdf/tools/VeraPdf.java'];
    run(jdk('javac'), ['-proc:none', '-encoding', 'UTF-8', '-d', out + '/classes', '-cp', CLI, ...probes]);
    const dump = (...args) => run(jdk('java'), ['-Dstdout.encoding=UTF-8', '-Dfile.encoding=UTF-8', '-cp', cp, ...args]).replaceAll('\r\n', '\n');
    const made = new Map();

    // The rule sets with their files.
    fs.writeFileSync(out + '/registry.json', dump(`-Dpeppolutils.referenceDate=${library('java-app').day}`, 'DumpRegistry'));
    run(cargo(), ['run', '--quiet', '--package', 'xtask', '--', 'rules-pack', out + '/registry.json', jar, out + '/rules']);
    for (const f of files(out + '/rules')) made.set(PORT + 'helger-phive-rules/' + f, out + '/rules/' + f);

    // Peppol identifiers and trust stores.
    const peppol = library('peppol-commons').version;
    write('codelists.rs', 'use crate::State;\n\n' + dump('Dump', peppol), PORT + 'helger-peppol/src/codelists.rs');
    write('smp-prod.pem', dump('TrustStores', 'prod'), PORT + 'helger-peppol/truststore/smp-prod.pem');
    write('smp-test.pem', dump('TrustStores', 'test'), PORT + 'helger-peppol/truststore/smp-test.pem');

    // The rules, the model and the tables of veraPDF.
    fs.mkdirSync(out + '/verapdf');
    dump('VeraPdf', out + '/verapdf');
    for (const f of files(out + '/verapdf')) made.set(PORT + 'verapdf/data/' + f, out + '/verapdf/' + f);

    // The texts of phlox.
    for (const name of ['codes', 'currency', 'labels'])
        for (const lang of ['en-GB', 'fr', 'de', 'es', 'nl']) {
            const table = dump('PhloxDump', name, lang);
            fs.writeFileSync(`${out}/phlox/${name}-${lang}.tsv`, table);
            if (lang === 'en-GB') fs.writeFileSync(`${out}/phlox/${name}.tsv`, table);
        }
    const utf8 = { env: { ...process.env, PYTHONIOENCODING: 'utf-8', PYTHONUTF8: '1' } };
    write('data.rs', run(python, [PORT + 'helger-phlox/tools/gen_data.py', out + '/phlox'], utf8).replaceAll('\r\n', '\n'), PORT + 'helger-phlox/src/data.rs');
    run(python, [PORT + 'helger-phlox/tools/gen_i18n.py', out + '/phlox', out + '/i18n.rs'], utf8);
    made.set(PORT + 'helger-phlox/src/i18n.rs', out + '/i18n.rs');

    // The order of the elements, as JAXB writes them.
    const ubl = jar + '/external/schemas/ubl21/', cii = jar + '/external/schemas/d16b/';
    const xsd = root => files(root).filter(f => f.endsWith('.xsd')).map(f => root + f);
    for (const [name, root, list] of [['ubl21_order.rs', 'Invoice', UBL.map(f => ubl + f)], ['cii_d16b_order.rs', 'rsm:CrossIndustryInvoice', xsd(cii)]]) {
        run(python, ['tools/schema-order/gen.py', out + '/' + name, root, ...list], utf8);
        made.set('crates/fakt-core/src/convert/' + name, out + '/' + name);
    }

    // Files as they are.
    for (const f of ['syntaxes.xml', 'value-providers.xml']) made.set(PORT + 'helger-ddd/data/' + f, jar + '/ddd/' + f);
    for (const f of ['peppol-identifiers-v1.xsd', 'peppol-smp-types-v1-ext.xsd']) made.set(PORT + 'helger-peppol/schemas/' + f, jar + '/external/schemas/' + f);
    for (const f of ['ws-addr.xsd', 'xmldsig-core-schema.xsd']) made.set(PORT + 'helger-peppol/schemas/' + f, jar + '/schemas/' + f);
    for (const f of files(jar + '/fonts').filter(f => /^SourceSansPro-.*\.ttf$/.test(f))) made.set('crates/fakt-core/data/fonts/' + f, jar + '/fonts/' + f);
    for (const f of ['visualization-template.ptpl', 'visualization-theme.json', ...['', '_fr', '_de', '_es', '_nl'].map(l => `visualization-labels${l}.properties`)]) made.set('crates/fakt-core/data/' + f, jar + '/com/facturxutils/core/internal/' + f);
    // The names of the fields of ebInterface, since Java 2.5.5.
    for (const f of files(jar + '/com/facturxutils/core').filter(f => /^national-labels.*\.properties$/.test(f))) made.set('crates/fakt-core/data/' + f, jar + '/com/facturxutils/core/' + f);
    const desktop = ORACLE + '/app/facturx-desktop/src/main/resources/com/facturxutils/desktop/';
    for (const f of files(desktop + 'codelists')) made.set('crates/fakt-views/codelists/' + f, desktop + 'codelists/' + f);
    made.set('crates/fakt-views/en16931-bt-paths.json', desktop + 'en16931-bt-paths.json');

    function write(name, content, target) {
        fs.writeFileSync(`${out}/${name}`, content);
        made.set(target, `${out}/${name}`);
    }
    // Compared without line ends: git may give the text files either kind.
    const plain = p => { const b = fs.readFileSync(p); return b.includes(0) ? b.toString('latin1') : b.toString('latin1').replaceAll('\r\n', '\n'); };
    const changed = [...made].filter(([target, source]) => !fs.existsSync(target) || plain(target) !== plain(source));
    const frames = PORT + 'helger-phive-rules/data/frames/';
    const gone = files(frames).filter(f => !made.has(frames + f));
    for (const [target, source] of changed) {
        say(`${check ? 'differs' : 'written'}  ${target}`);
        if (!check) fs.copyFileSync(source, target);
    }
    for (const f of gone) {
        say(`${check ? 'too many' : 'removed'}  ${frames}${f}`);
        if (!check) fs.rmSync(frames + f);
    }
    say(`${made.size} files made from the Java app, ${changed.length + gone.length} differ${check ? '' : 'ed'}.`);
    if (check && changed.length + gone.length) process.exitCode = 1;
}
/** The schemas an invoice or a credit note is made of. */
const UBL = ['maindoc/UBL-Invoice-2.1.xsd', 'maindoc/UBL-CreditNote-2.1.xsd', ...['CommonAggregateComponents', 'CommonBasicComponents',
    'CommonExtensionComponents', 'UnqualifiedDataTypes', 'QualifiedDataTypes'].map(n => `common/UBL-${n}-2.1.xsd`), '../../../schemas/CCTS_CCT_SchemaModule.xsd'];

function verify(record) {
    if (!fs.existsSync(CLI)) stop('Run `java` first.');
    const env = { ...process.env, PARITY_CLI: CLI, PARITY_DESKTOP: DESKTOP, PARITY_JAVA: ORACLE + '/app' };
    const paths = Object.keys(env).find(k => k.toUpperCase() === 'PATH');
    env[paths] = path.dirname(cargo()) + path.delimiter + env[paths];
    const failed = [];
    if (inJar()) failed.push('versions');
    data(true);
    if (process.exitCode) failed.push('data');
    for (const audit of ['rule-parity', 'feature-parity', 'line-parity']) {
        say(`\n${audit} ...`);
        const r = spawnSync(process.execPath, [`tools/${audit}/audit.mjs`, ...(record && audit === 'rule-parity' ? ['--record'] : [])], { env, stdio: 'inherit' });
        if (r.status !== 0) failed.push(audit);
    }
    say(failed.length ? `\nDifferent from Java: ${failed.join(', ')}.` : '\nRust answers as the Java app does.');
    process.exitCode = failed.length ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
    const [command, ...args] = process.argv.slice(2);
    try {
        switch (command) {
            case 'status': await status(); break;
            case 'diff': await diff(args[0], args[1]); break;
            case 'java': java(args); break;
            case 'data': data(args.includes('--check')); break;
            case 'classes': await classes(); break;
            case 'verify': verify(args.includes('--record')); break;
            default: say(text(fileURLToPath(import.meta.url)).match(/\/\*\*([\s\S]*?)\*\//)[1].replace(/^ \* ?/gm, '').trim()); process.exitCode = 2;
        }
    } catch (e) {
        if (!(e instanceof Stop)) throw e;
        console.error(e.message);
        process.exitCode = 1;
    }
}
