/** The line of every finding, in Java v2.4.9 and here. Run from the workspace root after
 * tools/rule-parity/audit.mjs, whose documents it uses, with JDK 25 in JAVA_HOME.
 *
 * The same text must give the same line: of the files as they are, and of what Java's editor makes of them.
 * Java writes a file anew when it opens it and puts the root element behind the XML declaration, so its lines
 * can differ from those of the file; how often is told, and is no failure.
 */
import fs from 'node:fs';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {cargo as findCargo} from '../upstream/upstream.mjs';

const java = process.env.PARITY_JAVA || 'C:/AI/Fakt-utils-release';
const cargo = findCargo();
const target = java + '/facturx-desktop/target/', work = 'target/line-parity/', files = work + 'files/', opened = work + 'java/';
const jars = [[target, /^original-fakt-utils-[\d.]+\.jar$/], [java + '/facturx-cli/target/', /^fakt-utils-cli-[\d.]+\.jar$/], [target, /^fakt-utils-[\d.]+\.jar$/]]
    .map(([dir, name]) => dir + fs.readdirSync(dir).find(f => name.test(f))).join(path.delimiter);
const run = (cmd, args) => {
    const r = spawnSync(cmd, args, {encoding: 'utf8', maxBuffer: 256 * 1024 * 1024});
    if (r.error) throw r.error;
    if (r.status !== 0) throw Error(r.stderr + r.stdout);
    return r.stdout.replaceAll('\r\n', '\n').split('\n').slice(0, -1);
};
const jdk = process.env.JAVA_HOME + '/bin/';
const lines = (...args) => run(jdk + 'java', ['-Xmx768m', '-cp', work + 'out' + path.delimiter + jars, 'com.facturxutils.desktop.Lines', ...args]);

fs.rmSync(work, {recursive: true, force: true});
fs.mkdirSync(files, {recursive: true});
for (const f of fs.readdirSync('target/rule-parity').filter(f => f.endsWith('.xml'))) fs.copyFileSync('target/rule-parity/' + f, files + f);
for (const f of process.argv.slice(2)) fs.copyFileSync(f, files + path.basename(f));
run(jdk + 'javac', ['-proc:none', '-cp', jars, '-d', work + 'out', 'tools/line-parity/Lines.java']);
lines('open', files, opened);

const found = {};
for (const dir of [files, opened]) {
    const ours = run(cargo, ['--offline', 'run', '-q', '-j', '4', '-p', 'fakt-app', '--example', 'lines', '--', dir]);
    const list = dir.slice(0, -1) + '.tsv';
    fs.writeFileSync(list, ours.map(l => l.split('\t').slice(0, 6).join('\t')).join('\n') + '\n');
    const theirs = lines('lines', dir, list);
    if (theirs.length !== ours.length) throw Error(theirs.length + ' lines for ' + ours.length + ' findings');
    let different = 0, told = 0;
    const seen = found[dir] = new Map();
    ours.forEach((line, i) => {
        const f = line.split('\t'), ourLine = f[6];
        // XML that cannot be read has no place in Java; here it is where the reader stopped.
        const extra = theirs[i] === '0' && ourLine !== '0';
        const key = [f[0], f[3], f[5]].join(' ');
        seen.set(key, theirs[i]);
        if (extra) told++;
        else if (theirs[i] !== ourLine) {
            different++;
            console.log(key + ': Java ' + theirs[i] + ', here ' + ourLine);
        }
    });
    console.log(dir, 'findings', ours.length, 'different', different, 'with a line only here', told);
    if (different) process.exitCode = 1;
}
let moved = 0;
for (const [key, line] of found[opened]) if (found[files].has(key) && found[files].get(key) !== line) moved++;
console.log('findings whose line in Java is not that of the file on disk:', moved);
