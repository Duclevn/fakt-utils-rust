/** Runs every rule set there is, old versions too, on documents of its kind, and compares Rust with Java.
 *
 *   node tools/rule-parity/rulesets.mjs FOLDER... [--per 40] [--broken 40] [--seed 1] [--cores 2] [--only TEXT]
 *
 * The FOLDERS hold XML documents in any depth. Helger's own are in src/test/resources of
 * https://github.com/phax/phive-rules, in the folder of the version they are for. Each rule set gets `per` documents
 * as they are, most of them such that its schema takes, those of its own version first, and `broken` damaged ones.
 * Where the two differ, a fresh Java is asked again, since Saxon computes a variable early once it was read often, which
 * can end a rule set that would else have an answer. Compared are the verdict of every step and
 * all findings with level, code, place and text; of a schema only the verdict. Differences go to
 * target/rulesets/differences.tsv, and how often each rule set was run and what it found to coverage.tsv there.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {parseArgs} from 'node:util';
import {cargo, parse} from '../upstream/upstream.mjs';
import {mutants} from './mutants.mjs';

const {values, positionals} = parseArgs({allowPositionals: true, options: {per: {type: 'string', default: '40'}, broken: {type: 'string', default: '40'}, seed: {type: 'string', default: '1'}, cores: {type: 'string', default: '2'}, only: {type: 'string', default: ''}}});
const work = 'target/rulesets/', folder = work + 'documents/';
const cli = process.env.PARITY_CLI || 'C:/AI/Fakt-utils-release/facturx-cli/target/fakt-utils-cli-2.5.1.jar';
const java = process.env.JAVA_HOME ? process.env.JAVA_HOME + '/bin/java' : 'java';
os.setPriority(os.constants.priority.PRIORITY_LOW);

let state = Number(values.seed) >>> 0;
const random = n => { state = (Math.imul(state, 1664525) + 1013904223) >>> 0; return Math.floor(state / 2 ** 32 * n); };
const some = (all, n) => { const left = [...all], out = []; while (out.length < n && left.length) out.push(left.splice(random(left.length), 1)[0]); return out; };
function run(command, args) {
    const r = spawnSync(command, args, {stdio: ['ignore', 'ignore', 'pipe'], maxBuffer: 1 << 28, encoding: 'utf8'});
    fs.appendFileSync(work + 'log.txt', r.stderr ?? '');
    if (r.status !== 0) throw Error(`${command} ended with ${r.status}: ${r.stderr?.slice(-2000)}`);
}
const askJava = (...args) => run(java, ['-Xmx4g', `-XX:ActiveProcessorCount=${values.cores}`, `-Dpeppolutils.referenceDate=${parse(fs.readFileSync('port-java-to-rust/UPSTREAM.toml', 'utf8').replaceAll('\r\n', '\n'))['java-app'].day}`, '-cp', cli, 'tools/rule-parity/RuleSets.java', ...args]);
const table = file => fs.readFileSync(work + file, 'utf8').split(/\r?\n/).filter(Boolean).map(l => l.split('\t'));

fs.rmSync(folder, {recursive: true, force: true});
fs.mkdirSync(folder, {recursive: true});
fs.writeFileSync(work + 'log.txt', '');
const documents = new Map(), roots = new Map();
for (const source of positionals.flatMap(p => fs.readdirSync(p, {recursive: true}).filter(f => /\.xml$/i.test(f)).map(f => path.join(p, f))).sort()) {
    const bytes = fs.readFileSync(source), xml = bytes.toString('utf8').replace(/^\ufeff/, '');
    const root = xml.replace(/<!--[\s\S]*?-->|<\?[\s\S]*?\?>/g, '').match(/^\s*<(?:([\w.-]+):)?([\w.-]+)([^>]*)/);
    if (!root || xml.includes('<!DOCTYPE') || xml.includes('\ufffd') || bytes.length > 300_000) continue;
    const uri = root[3].match(root[1] ? RegExp(`xmlns:${root[1]}\\s*=\\s*["']([^"']*)`) : /xmlns\s*=\s*["']([^"']*)/)?.[1] ?? '';
    const id = createHash('sha256').update(xml).digest('hex').slice(0, 16), kind = `${uri} ${root[2]}`;
    if (documents.has(id)) { documents.get(id).sources.push(source); continue; }
    documents.set(id, {id, kind, sources: [source], xml});
    if (!roots.has(kind)) roots.set(kind, []);
    roots.get(kind).push(id);
}
const write = (id, xml) => { const file = `${folder}${id}.xml`; if (!fs.existsSync(file)) fs.writeFileSync(file, xml); return file; };

// Which rule sets are for which kind of document.
// An envelope is for the rule set of what lies in it, so each is asked about; of the others three stand for all.
const isEnvelope = kind => kind.endsWith(' StandardBusinessDocument');
const samples = new Map([...roots].flatMap(([kind, ids]) => ids.slice(0, isEnvelope(kind) ? ids.length : 3).map(id => [write(id, documents.get(id).xml), id])));
fs.writeFileSync(work + 'samples.tsv', [...samples.keys()].join('\n') + '\n');
askJava('roots', work + 'samples.tsv', work + 'roots.tsv');
const kinds = new Map();
for (const [set, file, known] of table('roots.tsv')) {
    if (!kinds.has(set)) kinds.set(set, new Set());
    const {id, kind} = documents.get(samples.get(file));
    if (known === 'true') kinds.get(set).add(isEnvelope(kind) ? id : kind);
}

const list = [], lots = new Map();
const family = set => /xrechnung/.test(set) ? /xrechnung/i : /zugferd|factur-x/.test(set) ? /zugferd|factur/i : /^fr\./.test(set) ? /france/i : /en16931/.test(set) ? /en16931/i : /simplerinvoicing/.test(set) ? /simplerinvoicing/i : /cius-ro/.test(set) ? /cius-ro/i : /eracun/.test(set) ? /eracun/i : /srbdt/.test(set) ? /serbia/i : /pint/.test(set) ? /peppol-pint/i : /peppol/i;
for (const [set, known] of kinds) {
    if (!set.includes(values.only)) continue;
    const all = [...known].flatMap(k => roots.get(k) ?? [k]).map(id => documents.get(id));
    const version = set.split(':')[2], own = [], near = [], other = [];
    for (const d of all) {
        const s = d.sources.filter(s => family(set).test(s));
        (s.some(s => s.split(/[\\/]/).includes(version)) ? own : s.length ? near : other).push(d);
    }
    // Low profiles take few documents, so those that say they are of the profile come early.
    const profile = set.split(':')[1].replace(/^facturx-/, ''), says = d => d.sources.some(s => s.toLowerCase().split(/[\\/]/).includes(profile));
    const lot = [...some(own, 60), ...some([...near, ...other].filter(says), 60), ...some(near, 60), ...some(other, 60)];
    lots.set(set, [...new Set(lot)]);
}
fs.writeFileSync(work + 'lots.tsv', [...lots].flatMap(([set, lot]) => lot.map(d => `${set}\t${write(d.id, d.xml)}`)).join('\n') + '\n');
askJava('schema', work + 'lots.tsv', work + 'schema.tsv');
const takes = new Set(table('schema.tsv').filter(l => l[2] === 'true').map(l => l[0] + ' ' + l[1]));
for (const [set, lot] of lots) {
    const n = +values.per, fits = lot.filter(d => takes.has(`${set} ${folder}${d.id}.xml`));
    const taken = [...fits.slice(0, n / 2), ...some(fits.slice(n / 2), n / 4)];
    taken.push(...some(lot.filter(d => !taken.includes(d)), n - taken.length));
    for (const d of taken) list.push([set, write(d.id, d.xml), d.sources[0], 'as-is']);
    const small = taken.filter(d => d.xml.length < 60_000);
    // Damage tells more in a document that the schema takes.
    const base = small.filter(d => fits.includes(d)), damaged = base.length ? base : small;
    for (let i = 0; i < +values.broken && damaged.length; i++) {
        const d = damaged[i % damaged.length], ways = d.ways ??= [...mutants(d.xml)];
        if (!ways.length) continue;
        const at = random(ways.length);
        list.push([set, write(`${d.id}-${at}`, ways[at][1]), d.sources[0], ways[at][0]]);
    }
    for (const d of taken) delete d.ways;
}
fs.writeFileSync(work + 'list.tsv', list.map(l => l[0] + '\t' + l[1]).join('\n') + '\n');
console.log(`${documents.size} documents, ${kinds.size} rule sets, ${[...kinds].filter(k => !k[1].size).map(k => k[0]).join(' ') || 'none'} without documents, ${list.length} runs`);
askJava('run', work + 'list.tsv', work + 'java.tsv');
run(cargo(), ['run', '-q', '--offline', '--release', '-j', values.cores, '-p', 'fakt-core', '--example', 'rulesets', '--', work + 'list.tsv', work + 'rust.tsv', values.cores]);

const answersOf = (j, r) => facts(j) === facts(r);
const javaSays = table('java.tsv'), rustSays = table('rust.tsv'), differences = [], freshly = [], coverage = new Map();
const step = s => { const [verdict, ...found] = s.split(' \u2016 '); return {verdict, found: found.map(f => f.trim()).filter(Boolean)}; };
const facts = steps => steps.map(step).map(s => s.found.every(f => / - /.test(f.slice(0, 16))) && s.found.length ? s.verdict : [s.verdict, ...s.found].join(' | ')).join('\n');
const isBad = steps => steps.some(s => /^(INVALID|exception)/.test(s));
for (let [i, [set, file, ...j]] of javaSays.entries()) {
    const r = rustSays[i].slice(2);
    if (!answersOf(j, r)) {
        fs.writeFileSync(work + 'again.tsv', `${set}\t${file}\n`);
        askJava('run', work + 'again.tsv', work + 'answer.tsv');
        const again = table('answer.tsv')[0].slice(2);
        if (answersOf(again, r)) freshly.push([set, file]);
        j = again;
    }
    const c = coverage.get(set) ?? {runs: 0, valid: 0, reached: 0, codes: new Set()};
    coverage.set(set, c);
    c.runs++;
    if (!isBad(j)) c.valid++;
    if (j.some((s, n) => n && !s.startsWith('SKIPPED'))) c.reached++;
    for (const f of j.flatMap(s => step(s).found)) c.codes.add(f.split(' ')[1]);
    if (answersOf(j, r)) continue;
    const kind = isBad(j) === isBad(r) ? (/Transformation fatal error|exception/.test(j.join()) ? 'java gave up' : 'findings') : isBad(j) ? 'RUST ACCEPTS' : 'RUST REJECTS';
    differences.push([kind, set, file, list[i][3], list[i][2], j.join(' ;; '), r.join(' ;; ')].join('\t'));
}
fs.writeFileSync(work + 'differences.tsv', differences.sort().join('\n') + '\n');
fs.writeFileSync(work + 'coverage.tsv', 'rule set\truns\tvalid\tpast the schema\tcodes\n' + [...coverage].map(([s, c]) => [s, c.runs, c.valid, c.reached, c.codes.size].join('\t')).join('\n') + '\n');
const count = {};
for (const d of differences) count[d.split('\t')[0]] = (count[d.split('\t')[0]] ?? 0) + 1;
console.log(`${javaSays.length} runs of ${coverage.size} rule sets, ${[...coverage.values()].filter(c => c.reached).length} of them past the schema; differences: ${JSON.stringify(count)}; alike only when a fresh Java was asked: ${freshly.length}`);
process.exitCode = Object.keys(count).some(k => k !== 'java gave up') ? 1 : 0;
