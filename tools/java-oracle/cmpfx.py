#!/usr/bin/env python3
"""cmpfx.py DIR [LIST]: compares DIR/java and DIR/rust Factur-X PDFs (or error texts):
attachments byte for byte, XMP and document information with dates and ids masked. The pages have a layout of their own."""
import sys, os, subprocess, tempfile, re, glob
d = sys.argv[1]
jd, rd = os.path.join(d, 'java'), os.path.join(d, 'rust')
names = sorted(os.listdir(jd))
def run(*a):
    return subprocess.run(a, capture_output=True).stdout
MASK = [(re.compile(rb'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:\d\d)?'), b'DATE'),
        (re.compile(rb'uuid:[0-9a-fA-F-]+'), b'UUID'),
        (re.compile(rb'fakt-utils \d+\.\d+\.\d+'), b'mustangproject'),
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
        if k in ('CreationDate', 'ModDate', 'File size', 'Producer', 'Creator', 'Pages'):
            continue
        out.append(l)
    return out
def attachments(p, t):
    os.makedirs(t, exist_ok=True)
    subprocess.run(['pdfdetach', '-saveall', '-o', t, p], capture_output=True)
    return {os.path.basename(f): open(f, 'rb').read() for f in glob.glob(os.path.join(t, '*'))}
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
        if why: bad.append((n, why))
        else: same += 1
print(f'{same} same, {len(bad)} different')
open(os.path.join(d, 'diff.txt'), 'w').write('\n'.join(f'{n}\t{w}' for n, w in bad))
