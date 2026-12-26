/** Breaks an invoice in every way its elements allow. For mutations.mjs and rulesets.mjs. */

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

// What a value is replaced with.
const texts = ['', ' ', 'x', '0', '-1', '1', '100', '1e2', '1.005', '0.001', '+5', '.5', '5.', '1,5', '\u0661', 'INF', 'NaN', 'true', 'EUR', 'VAT', 'S', 'E', 'AE', 'O', 'Z', 'K', 'FR', 'DE', '380', '381', '58', '30', '2026-02-30', '2026-02-28', '20260228', '20260230', '2026-02-28Z',
    '12345678901234567890.123456789', '#SKONTO#TAGE=14#PROZENT=2.00#', '0088:1234567890128', 'a@b.de', '\u{1f49b}'];

/** Every way to break the invoice `xml`, as [what was done, the invoice]. */
export function* mutants(xml) {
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
