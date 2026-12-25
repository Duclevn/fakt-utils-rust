/** Breaks real invoices in every way their elements allow, and asks Java and Rust about each result.
 *
 *   node tools/rule-parity/mutations.mjs INVOICES-FOLDER [--per-format 2] [--limit 250] [--seed 1] [--cores 2] [--convert]
 *
 * With --convert it is not the verdicts that are compared but the invoices converted to the other syntax.
 * INVOICES-FOLDER holds invoices in any depth; of each of its folders the ones with the most kinds of elements are
 * taken. Differences go to target/mutations/differences.tsv: the changed invoice stays beside it. A difference is a
 * bug in Rust, unless RULE-PARITY.md lists it.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {parseArgs} from 'node:util';
import {cargo} from '../upstream/upstream.mjs';

const {values, positionals} = parseArgs({allowPositionals: true, options: {'per-format': {type: 'string', default: '2'}, limit: {type: 'string', default: '250'}, seed: {type: 'string', default: '1'}, cores: {type: 'string', default: '2'}, convert: {type: 'boolean', default: false}}});
const work = values.convert ? 'target/conversions/' : 'target/mutations/', folder = work + 'invoices/';
const cli = process.env.PARITY_CLI || 'C:/AI/Fakt-utils-release/facturx-cli/target/fakt-utils-cli-2.4.9.jar';
const java = process.env.JAVA_HOME ? process.env.JAVA_HOME + '/bin/java' : 'java';

// It runs for minutes: the computer stays free for other work. What it starts has the same priority.
os.setPriority(os.constants.priority.PRIORITY_LOW);

let state = Number(values.seed) >>> 0;
const random = n => { state = (Math.imul(state, 1664525) + 1013904223) >>> 0; return Math.floor(state / 2 ** 32 * n); };

function invoices(dir) {
    const here = [], below = [];
    for (const e of fs.readdirSync(dir, {withFileTypes: true})) {
        const p = path.join(dir, e.name);
        if (e.isDirectory()) below.push(...invoices(p));
        else if (/\.xml$/i.test(e.name) && fs.statSync(p).size < 60_000) here.push(p);
    }
    const kinds = here.map(p => [new Set(fs.readFileSync(p, 'utf8').match(/<[\w:]+/g)).size, p]).sort((a, b) => b[0] - a[0] || a[1].localeCompare(b[1]));
    // The richest, and one of the middle.
    const taken = kinds.slice(0, values['per-format'] - 1).concat(kinds.slice(kinds.length >> 1, (kinds.length >> 1) + 1));
    return [...new Set(taken.map(k => k[1]))].concat(below);
}

/** The elements as [name, path, start, start of content, end of content, end], or nothing for XML not as simple. */
function elements(xml) {
    const out = [], open = [];
    for (const m of xml.matchAll(/<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<\?[\s\S]*?\?>|<(\/?)([\w.:-]+)((?:\s+[\w.:-]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>/g)) {
        if (m[2] === undefined) continue;
        const end = m.index + m[0].length;
        if (m[1]) {
            const e = open.pop();
            if (!e || e.name !== m[2]) return [];
            Object.assign(e, {contentEnd: m.index, end});
        } else {
            const e = {name: m[2], path: (open.at(-1)?.path ?? '') + '/' + m[2], start: m.index, content: end, contentEnd: end, end, attributes: m[3], isEmpty: !!m[4], isLeaf: true};
            for (const o of open) o.isLeaf = false;
            out.push(e);
            if (!m[4]) open.push(e);
        }
    }
    return open.length ? [] : out;
}

const texts = ['', ' ', 'x', '0', '-1', '1', '100', '1e2', '1.005', '0.001', '+5', '.5', '5.', '1,5', '\u0661', 'INF', 'NaN', 'true', 'EUR', 'VAT', 'S', 'E', 'AE', 'O', 'Z', 'K', 'FR', 'DE', '380', '381', '58', '30', '2026-02-30', '2026-02-28', '20260228', '20260230', '2026-02-28Z',
    '12345678901234567890.123456789', '#SKONTO#TAGE=14#PROZENT=2.00#', '0088:1234567890128', 'a@b.de', '\u{1f49b}'];
function* mutants(xml) {
    const all = elements(xml), seen = new Map();
    const replace = (from, to, text) => xml.slice(0, from) + text + xml.slice(to);
    for (const [i, e] of all.entries()) {
        const times = seen.get(e.path) ?? 0;
        seen.set(e.path, times + 1);
        if (times > 1 || e.path.split('/').length < 3) continue;
        const whole = xml.slice(e.start, e.end), content = xml.slice(e.content, e.contentEnd);
        yield ['delete', replace(e.start, e.end, '')];
        yield ['double', replace(e.end, e.end, whole)];
        yield ['unknown', replace(e.start, e.start, '<unknown/>')];
        const next = all.slice(i + 1).find(o => o.start >= e.end && !xml.slice(e.end, o.start).trim());
        if (next) yield ['swap', xml.slice(0, e.start) + xml.slice(next.start, next.end) + xml.slice(e.end, next.start) + whole + xml.slice(next.end)];
        for (const a of e.attributes.matchAll(/\s+([\w.:-]+)\s*=\s*("[^"]*"|'[^']*')/g)) {
            if (a[1].startsWith('xmlns')) continue;
            const at = xml.indexOf(a[0], e.start), end = at + a[0].length;
            yield ['no-' + a[1], replace(at, end, '')];
            for (const v of ['', 'x', ' ' + a[2].slice(1, -1) + ' ', a[2].slice(1, -1).toLowerCase()]) yield [a[1] + '=' + v, replace(at, end, ` ${a[1]}="${v}"`)];
        }
        yield ['attribute', replace(e.content - (e.isEmpty ? 2 : 1), e.content - (e.isEmpty ? 2 : 1), ' zzz="1"')];
        if (e.isEmpty) continue;
        yield ['empty', replace(e.content, e.contentEnd, '')];
        yield ['text', replace(e.content, e.content, 'x')];
        if (!e.isLeaf) continue;
        const middle = e.content + (content.length >> 1);
        for (const [name, t] of [['spaces', `\n ${content} `], ['nbsp', `\u00a0${content}`], ['cdata', `<![CDATA[${content}]]>`], ['lower', content.toLowerCase()], ['upper', content.toUpperCase()], ['zero', content + '0'], ['minus', '-' + content], ['cut', content.slice(0, -1)]]) {
            if (t !== content) yield [name, replace(e.content, e.contentEnd, t)];
        }
        yield ['comment', replace(middle, middle, '<!--c-->')];
        yield ['child', replace(middle, middle, '<unknown/>')];
        for (const t of texts) yield ['=' + t, replace(e.content, e.contentEnd, t)];
    }
}

function run(command, args) {
    const r = spawnSync(command, args, {stdio: ['ignore', 'ignore', 'inherit'], maxBuffer: 1 << 28});
    if (r.status !== 0) throw Error(`${command} ended with ${r.status}`);
}

fs.rmSync(work, {recursive: true, force: true});
fs.mkdirSync(folder, {recursive: true});
const index = new Map();
for (const source of invoices(positionals[0])) {
    const xml = fs.readFileSync(source, 'utf8');
    let made = [...mutants(xml)];
    while (made.length > +values.limit) made.splice(random(made.length), 1);
    // The France CTC rules run on top of the others only when asked for.
    const prefix = /france-ctc/.test(source) && !/extended/.test(source) ? 'ctc-' : '';
    for (const [kind, text] of [['as-is', xml], ...made]) {
        const name = `${prefix}${String(index.size).padStart(6, '0')}.xml`;
        index.set(name, [source, kind]);
        fs.writeFileSync(folder + name, text);
    }
}
console.log(`${index.size} invoices`);
run(java, ['-Xmx3g', `-XX:ActiveProcessorCount=${values.cores}`, '-cp', cli, 'tools/rule-parity/Verdicts.java', folder, work + 'java.tsv', ...(values.convert ? ['convert'] : [])]);
run(cargo(), ['run', '-q', '--offline', '--release', '-j', values.cores, '-p', 'fakt-core', '--example', 'verdicts', '--', folder, work + 'rust.tsv', values.cores, ...(values.convert ? ['convert'] : [])]);
const answers = file => new Map(fs.readFileSync(work + file, 'utf8').split(/\r?\n/).filter(Boolean).map(l => l.split('\t')).map(([name, ...rest]) => [name, rest]));
const rust = answers('rust.tsv'), differences = [];
// Which rules spoke and where; the texts of the engines' own errors differ. A schema error is one fact, however many are told.
const facts = ([verdict, issues]) => {
    if (values.convert) return `${verdict} ${issues}`;
    const all = issues.split(' \u2016 ').filter(i => !/ Transformation fatal error/.test(i)).map(i => i.replace(/^((\S+ ){2}(invalid|XSD\S*|XML\S*)) .*/s, '$1'));
    return [verdict, ...new Set(all)].sort().join(' | ');
};
for (const [name, answer] of answers('java.tsv')) {
    const other = rust.get(name);
    if (facts(answer) === facts(other)) continue;
    // Saxon may work out a variable that a rule does not need yet, and so end the rules with an error where Rust
    // names the rule that is broken. When it does so depends on what it has run before.
    const javaGaveUp = answer[0] === 'invalid' && other[0] === 'invalid' && / ERROR invalid /.test(answer[1]) && !/ ERROR invalid /.test(other[1]);
    const kind = javaGaveUp ? 'java gave up' : answer[0] === other[0] ? 'issues' : other[0] === 'valid' || other[0] === 'converted' ? 'RUST ACCEPTS' : 'RUST REJECTS';
    differences.push([kind, name, ...index.get(name), answer.join(' '), other.join(' ')].join('\t'));
}
fs.writeFileSync(work + 'differences.tsv', differences.sort().join('\n') + '\n');
const real = differences.filter(d => !d.startsWith('java gave up')).length;
console.log(`${real} differences, in ${work}differences.tsv; in ${differences.length - real} more Java's rules ended with an error of their own`);
process.exitCode = real ? 1 : 0;
