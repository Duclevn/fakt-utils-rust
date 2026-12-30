#!/usr/bin/env python3
"""cmpfx.py DIR [LIST]: compares DIR/java and DIR/rust Factur-X PDFs (or error texts):
attachments byte for byte, XMP and document information with dates and ids masked, page words."""
import sys, os, subprocess, tempfile, re, glob
d = sys.argv[1]
jd, rd = os.path.join(d, 'java'), os.path.join(d, 'rust')
names = sorted(os.listdir(jd))
def run(*a):
    return subprocess.run(a, capture_output=True).stdout
MASK = [(re.compile(rb'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:\d\d)?'), b'DATE'),
        (re.compile(rb'uuid:[0-9a-fA-F-]+'), b'UUID'),
        (re.compile(rb'fakt-utils R?\d+\.\d+\.\d+(?:-[A-Za-z]+\d+)?'), b'mustangproject'),
        (re.compile(rb'@0x[0-9a-f]+'), b'@0x0'),
        # Known difference: the JAXB DOM node of a UBL schema rejection is written another way.
        (re.compile(rb'ErrorFieldName=.*?\n; ErrorLocation', re.S), b'ErrorFieldName=...; ErrorLocation')]
def mask(b):
    for r, s in MASK:
        b = r.sub(s, b)
    return b
def info(p):
    out = []
    for l in run('pdfinfo', '-isodates', p).decode('utf-8', 'replace').splitlines():
        k = l.split(':', 1)[0]
        if k in ('CreationDate', 'ModDate', 'File size', 'Producer', 'Creator'):
            continue
        out.append(l)
    return out
def attachments(p, t):
    os.makedirs(t, exist_ok=True)
    subprocess.run(['pdfdetach', '-saveall', '-o', t, p], capture_output=True)
    return {os.path.basename(f): open(f, 'rb').read() for f in glob.glob(os.path.join(t, '*'))}
WRE = re.compile(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">(.*?)</word>|<page width="([\d.]+)" height="([\d.]+)">')
def words(p):
    found = WRE.findall(run('pdftotext', '-bbox', p, '-').decode('utf-8', 'replace'))
    # The pdftotext that comes with Git for Windows knows no -bbox and would make every page look the same.
    assert found, 'pdftotext -bbox found no words in ' + p
    return found
NEAR = 0
def same_words(a, b):
    # Positions may differ by float rounding (1e-5 pt); count those apart.
    global NEAR
    if len(a) != len(b): return False
    exact = True
    for x, y in zip(a, b):
        if x[4] != y[4]: return False
        for u, v in zip(x[:4] + x[5:], y[:4] + y[5:]):
            if u != v:
                exact = False
                if abs(float(u or 0) - float(v or 0)) > 0.001: return False
    if not exact: NEAR += 1
    return True
same = 0; bad = []
with tempfile.TemporaryDirectory() as t:
    for n in names:
        a, b = os.path.join(jd, n), os.path.join(rd, n)
        if not os.path.exists(b):
            bad.append((n, 'missing in rust')); continue
        ab, bb = open(a, 'rb').read(), open(b, 'rb').read()
        ea, eb = not ab.startswith(b'%PDF'), not bb.startswith(b'%PDF')
        why = None
        if ea or eb:
            if mask(ab) != mask(bb):
                why = f'{ab[:300]!r} | {bb[:300]!r}'
        else:
            if info(a) != info(b):
                why = f'info {set(info(a)) ^ set(info(b))}'
            elif mask(run('pdfinfo', '-meta', a)) != mask(run('pdfinfo', '-meta', b)):
                why = 'xmp'
            else:
                xa, xb = attachments(a, os.path.join(t, 'a' + n)), attachments(b, os.path.join(t, 'b' + n))
                if xa != xb:
                    why = f'attachments {sorted(xa)} vs {sorted(xb)}' + ('' if sorted(xa) != sorted(xb) else ' (bytes differ)')
                elif not same_words(words(a), words(b)):
                    why = 'page words'
        if why: bad.append((n, why))
        else: same += 1
print(f'{same} same ({NEAR} with positions within 0.001 pt), {len(bad)} different')
open(os.path.join(d, 'diff.txt'), 'w').write('\n'.join(f'{n}\t{w}' for n, w in bad))
