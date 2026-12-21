#!/usr/bin/env python3
"""pixcmp.py JAVADIR RUSTDIR DPI [N] [OFFSET]: renders both PDFs with pdftoppm and counts differing pixels."""
import sys, os, subprocess, tempfile, glob
jd, rd, dpi = sys.argv[1], sys.argv[2], sys.argv[3]
n = int(sys.argv[4]) if len(sys.argv) > 4 else None
off = int(sys.argv[5]) if len(sys.argv) > 5 else 0
names = sorted(f for f in os.listdir(jd) if open(os.path.join(jd, f), 'rb').read(5) == b'%PDF-')
names = names[off:off + n] if n else names[off:]
def render(p, out):
    subprocess.run(['pdftoppm', '-r', dpi, '-gray', p, out], check=True)
    return sorted(glob.glob(out + '*.pgm'))
def pgm(p):
    d = open(p, 'rb').read()
    parts = d.split(b'\n', 3)
    w, h = map(int, parts[1].split())
    return w, h, parts[3]
same = 0; bad = []
with tempfile.TemporaryDirectory() as t:
    for nm in names:
        a = render(os.path.join(jd, nm), os.path.join(t, 'a'))
        b = render(os.path.join(rd, nm), os.path.join(t, 'b'))
        worst = 0
        if len(a) != len(b):
            worst = -1
        else:
            for pa, pb in zip(a, b):
                wa, ha, da = pgm(pa); wb, hb, db = pgm(pb)
                if (wa, ha) != (wb, hb):
                    worst = -2; break
                cnt = sum(1 for x, y in zip(da, db) if abs(x - y) > 64)
                worst = max(worst, cnt)
        for f in glob.glob(os.path.join(t, '*.pgm')):
            os.remove(f)
        if worst == 0: same += 1
        else: bad.append((worst, nm))
print(f'{same} same, {len(bad)} different')
for w, nm in sorted(bad, reverse=True)[:40]:
    print(w, nm)
