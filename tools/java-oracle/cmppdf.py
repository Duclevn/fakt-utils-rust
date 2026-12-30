#!/usr/bin/env python3
"""cmppdf.py LIST JAVADIR RUSTDIR [N]: compares the words (text and position) of the PDFs."""
import sys, os, subprocess, hashlib, re
lst, jd, rd = sys.argv[1:4]
limit = int(sys.argv[4]) if len(sys.argv) > 4 else None
files = [l.strip() for l in open(lst) if l.strip()][:limit]
def name(f): return hashlib.md5(f.encode()).hexdigest()[:12] + "_" + os.path.basename(f) + ".pdf"
W = re.compile(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">(.*?)</word>')
def words(p):
    b = open(p, 'rb').read(5)
    if b != b'%PDF-':
        return ('ERR', open(p, 'rb').read().decode('utf-8', 'replace')[:200])
    out = subprocess.run(['pdftotext', '-bbox', p, '-'], capture_output=True).stdout.decode('utf-8', 'replace')
    pages = out.split('<page ')[1:]
    # The pdftotext that comes with Git for Windows knows no -bbox and would make every page look the same.
    assert W.search(out), 'pdftotext -bbox found no words in ' + p
    return [[(float(a), float(b), float(c), float(d), t) for a, b, c, d, t in W.findall(pg)] for pg in pages]
same = diff = 0
bad = []
for f in files:
    n = name(f)
    a = words(os.path.join(jd, n)); b = words(os.path.join(rd, n))
    ok = True; why = ''
    if isinstance(a, tuple) or isinstance(b, tuple):
        ok = (isinstance(a, tuple) and isinstance(b, tuple))
        why = f'{a[1] if isinstance(a, tuple) else "PDF"} | {b[1] if isinstance(b, tuple) else "PDF"}'
    elif len(a) != len(b):
        ok = False; why = f'pages {len(a)} vs {len(b)}'
    else:
        for pi, (pa, pb) in enumerate(zip(a, b)):
            if len(pa) != len(pb):
                ok = False; why = f'page {pi+1}: words {len(pa)} vs {len(pb)}'
                for wa, wb in zip(pa, pb):
                    if wa[4] != wb[4] or abs(wa[0]-wb[0]) > 0.02 or abs(wa[1]-wb[1]) > 0.02:
                        why += f' first diff {wa} vs {wb}'; break
                break
            for wa, wb in zip(pa, pb):
                if wa[4] != wb[4] or any(abs(x - y) > 0.02 for x, y in zip(wa[:4], wb[:4])):
                    ok = False; why = f'page {pi+1}: {wa} vs {wb}'; break
            if not ok: break
    if ok: same += 1
    else:
        diff += 1; bad.append(f'{f}\t{why}')
print(f'{same} same, {diff} different')
open(os.path.join(rd, 'diff.txt'), 'w').write('\n'.join(bad))
