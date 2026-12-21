#!/usr/bin/env python3
"""Compares `fakt-utils validate` with the Java CLI's JSON like compare.py, but treats findings of
one object (consecutive findings with the same location) as a set: veraPDF reports several
failed rules of one object in an order that changes between Java VM runs.

Usage: cmpvera.py <fakt-utils binary> <java-json-dir> <file-list>
"""
import json, os, re, subprocess, sys

def norm(d):
    if "issues" not in d:
        return d
    out, run = [], []
    def flush():
        out.extend(sorted(run, key=lambda i: json.dumps(i, sort_keys=True)))
        run.clear()
    for i in d["issues"]:
        if run and run[-1]["location"] != i["location"]:
            flush()
        run.append(i)
    flush()
    return dict(d, issues=out)

binary, java_dir, listing = sys.argv[1:4]
same = n = 0
for p in [l.rstrip("\n") for l in open(listing, encoding="utf-8") if l.strip()]:
    name = re.sub(r"^.*?/corpus/", "", p).replace("/", "__") + ".json"
    name = name if os.path.exists(os.path.join(java_dir, name)) else p.strip("/").replace("/", "__") + ".json"
    jp = os.path.join(java_dir, name)
    if not os.path.exists(jp):
        continue
    n += 1
    r = subprocess.run([binary, "validate", p], capture_output=True, text=True, timeout=300)
    a = norm(json.loads(open(jp, encoding="utf-8").read()))
    b = norm(json.loads((r.stdout or r.stderr)))
    if a == b:
        same += 1
        continue
    print("DIFF", os.path.basename(p))
    ia, ib = a.get("issues", []), b.get("issues", [])
    va = [(i["code"], i["location"]) for i in ia if i["code"].startswith("VERAPDF")]
    vb = [(i["code"], i["location"]) for i in ib if i["code"].startswith("VERAPDF")]
    for x in va:
        if x not in vb: print("   java only:", *x)
    for x in vb:
        if x not in va: print("   rust only:", *x)
    if va == vb or sorted(va) == sorted(vb):
        if sorted(va) == sorted(vb) and va != vb: print("   order differs")
        else:
            for x, y in zip(ia, ib):
                if x != y: print("   first diff:", {k: (x[k], y.get(k)) for k in x if x[k] != y.get(k)}); break
print(f"compared {n}, same {same}")
