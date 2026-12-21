#!/usr/bin/env python3
"""cmpsan.py JAVADIR RUSTDIR: compares the fonts, /AF, /AcroForm and embedded file names of sanitized PDFs."""
import sys, os, hashlib, logging
logging.disable(logging.CRITICAL)
from pypdf import PdfReader
from pypdf.generic import IndirectObject, DictionaryObject, ArrayObject, StreamObject
jd, rd = sys.argv[1:3]
def r(o):
    return o.get_object() if isinstance(o, IndirectObject) else o
def num(v):
    try: return round(float(v), 3)
    except Exception: return str(v)
def font_sig(f):
    f = r(f)
    sig = {k: str(r(f.get(k))) for k in ('/Subtype', '/BaseFont') if k in f}
    e = r(f.get('/Encoding'))
    sig['/Encoding'] = str(e) if not isinstance(e, DictionaryObject) else 'dict:' + str({k: str(r(v)) for k, v in e.items()})
    for k in ('/FirstChar', '/LastChar'):
        if k in f: sig[k] = int(r(f[k]))
    if '/Widths' in f: sig['/Widths'] = [num(r(w)) for w in r(f['/Widths'])]
    fd = r(f.get('/FontDescriptor'))
    if fd is not None:
        for k in ('/FontName', '/Flags', '/FontWeight', '/ItalicAngle', '/Ascent', '/Descent', '/CapHeight', '/XHeight', '/StemV'):
            if k in fd: sig['fd' + k] = num(r(fd[k])) if k != '/FontName' else str(r(fd[k]))
        if '/FontBBox' in fd: sig['fd/FontBBox'] = [num(r(x)) for x in r(fd['/FontBBox'])]
        for k in ('/FontFile', '/FontFile2', '/FontFile3'):
            if k in fd:
                s = r(fd[k])
                sig['fd' + k] = hashlib.md5(s.get_data()).hexdigest()[:10]
                if '/Length1' in s: sig['fd' + k + 'L1'] = int(r(s['/Length1']))
    return sig
def resources_fonts(res, out, path, seen):
    res = r(res)
    if res is None: return
    for name, f in (r(res.get('/Font')) or {}).items():
        out[path + name] = font_sig(f)
    for name, x in (r(res.get('/XObject')) or {}).items():
        x = r(x)
        if x.get('/Subtype') == '/Form' and id(x) not in seen:
            seen.add(id(x))
            resources_fonts(x.get('/Resources'), out, path + name + '>', seen)
def ef_names(node, out, depth=0):
    node = r(node)
    if node is None or depth > 20: return
    if '/Names' in node:
        a = r(node['/Names'])
        out += [str(r(a[i])) for i in range(0, len(a), 2)]
    for k in r(node.get('/Kids')) or []:
        ef_names(k, out, depth + 1)
def sig(p):
    rd_ = PdfReader(p)
    cat = rd_.trailer['/Root']
    s = {'acroform': '/AcroForm' in cat, 'af': len(r(cat['/AF'])) if '/AF' in cat else None}
    names = []
    if '/Names' in cat and '/EmbeddedFiles' in r(cat['/Names']): ef_names(r(cat['/Names'])['/EmbeddedFiles'], names)
    s['ef'] = names
    fonts = {}
    for i, pg in enumerate(rd_.pages):
        resources_fonts(pg.get('/Resources'), fonts, f'p{i}:', set())
    s['fonts'] = fonts
    return s
same = diff = 0
replaced = 0
for n in sorted(os.listdir(jd), key=lambda x: int(x.split('.')[0])):
    a, b = os.path.join(jd, n), os.path.join(rd, n)
    try:
        sa, sb = sig(a), sig(b)
    except Exception as e:
        print(n, 'ERR', e); diff += 1; continue
    replaced += sum(1 for f in sa['fonts'].values() if f.get('/Subtype') == '/TrueType' and 'fd/FontFile2' in f)
    if sa == sb: same += 1
    else:
        diff += 1
        for k in ('acroform', 'af', 'ef'):
            if sa[k] != sb[k]: print(n, k, sa[k], sb[k])
        for k in sorted(set(sa['fonts']) | set(sb['fonts'])):
            fa, fb = sa['fonts'].get(k), sb['fonts'].get(k)
            if fa != fb:
                print(n, k, {x: (fa or {}).get(x) for x in set(fa or {}) | set(fb or {}) if (fa or {}).get(x) != (fb or {}).get(x)}, '| rust', {x: (fb or {}).get(x) for x in set(fa or {}) | set(fb or {}) if (fa or {}).get(x) != (fb or {}).get(x)})
                break
print(f'{same} same, {diff} different; {replaced} embedded TrueType fonts in the Java output')
