#!/usr/bin/env python3
"""cmpdir.py CMD LIST OUT: runs the Rust oracle and compares with OUT/java (made earlier)."""
import sys, os, subprocess, hashlib, re
cmd, lst, out = sys.argv[1:4]
files = [l.rstrip('\n') for l in open(lst, encoding='utf-8') if l.strip()]
def name(f): return hashlib.md5(f.encode()).hexdigest()[:12] + "_" + os.path.basename(f)
os.makedirs(f"{out}/rust", exist_ok=True)
rin = "".join(f"{cmd}\t{f}\t{out}/rust/{name(f)}\n" for f in files)
subprocess.run(["/home/claude/fakt-target/release/examples/oracle"], input=rin.encode(), check=True)
def norm(b):
    s = b.decode('utf-8', 'replace')
    s = re.sub(r'SingleError@0x[0-9a-f]{8}', 'SingleError@0x00000000', s)
    s = re.sub(r'ErrorFieldName=.*?\n; ErrorLocation', 'ErrorFieldName=…; ErrorLocation', s, flags=re.S)
    s = re.sub(r'\.facturx-cii2ubl-input-\d+\.xml', '.facturx-cii2ubl-input-N.xml', s)
    return s
same = diff = 0; bad = []
for f in files:
    a = norm(open(f"{out}/java/{name(f)}", 'rb').read()); b = norm(open(f"{out}/rust/{name(f)}", 'rb').read())
    if a == b: same += 1
    else: diff += 1; bad.append(f)
print(f"{cmd}: {same} same, {diff} different")
open(f"{out}/diff.txt", "w").write("\n".join(bad))
