// Audit the conversion oracle itself. A unique text or attribute sentinel
// missing from both the Java output and its loss report must have a Rust warning.
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';

const read = name => readFileSync('target/feature/'+name, 'utf8');
const extra = new Map(read('extra.tsv').trimEnd().split(/\r?\n/).map(s => s.split('\t')));
let count=0, kept=0, reported=0, silent=0;
for (const row of read('variants.tsv').trimEnd().split(/\r?\n/)) {
    const [file,,status] = row.split('\t');
    if (status !== 'ok') continue;
    const key='variants/'+file;
    const marker=read(key).match(/MARK[0-9]+Z/)?.[0];
    if (!marker) continue;
    ++count;
    if (read(key+'.java').includes(marker)) ++kept;
    else if (read(key+'.loss').includes(marker)) ++reported;
    else {
        assert(extra.get(key)?.includes(marker), key+' lost '+marker+' without a warning');
        ++silent;
    }
}
console.log({count,kept,reported,silent});
assert(count>0 && silent>0);
