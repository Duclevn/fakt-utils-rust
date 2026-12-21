#!/usr/bin/env python3
"""cmp.py CMD LIST OUTDIR: runs the Java and Rust oracles on every file of LIST and compares."""
import sys, os, subprocess, hashlib
cmd, lst, out = sys.argv[1:4]
files = [l.rstrip('\n') for l in open(lst, encoding='utf-8') if l.strip()]
os.makedirs(f"{out}/java", exist_ok=True); os.makedirs(f"{out}/rust", exist_ok=True)
def name(f): return hashlib.md5(f.encode()).hexdigest()[:12] + "_" + os.path.basename(f)
skip_java = '--rust-only' in sys.argv
if not skip_java:
    jin = "".join(f"{cmd}\t{f}\t{out}/java/{name(f)}\n" for f in files)
    subprocess.run(["java", "-cp", "/home/claude/oracle2/classes:/home/claude/javabuild:/home/claude/javadeps/*",
                    "com.facturxutils.cli.Oracle"], input=jin.encode(), stderr=subprocess.DEVNULL, check=True)
rin = "".join(f"{cmd}\t{f}\t{out}/rust/{name(f)}\n" for f in files)
subprocess.run(["/home/claude/fakt-target/release/examples/oracle"], input=rin.encode(), check=True)
same = diff = 0; bad = []
for f in files:
    a = open(f"{out}/java/{name(f)}", 'rb').read(); b = open(f"{out}/rust/{name(f)}", 'rb').read()
    if a == b: same += 1
    else: diff += 1; bad.append(f)
print(f"{cmd}: {same} same, {diff} different")
open(f"{out}/diff.txt", "w").write("\n".join(bad))
