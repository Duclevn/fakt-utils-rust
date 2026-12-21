#!/usr/bin/env python3
"""Compares `fakt-utils validate` with the Java CLI's JSON, file by file.

Usage: compare.py <fakt-utils binary> <java-json-dir> <file-list> [command]
The Java JSON comes from Batch.java (one file per input, named after its path below "corpus/").
Prints how many outputs are byte-identical and groups the differences by kind.
"""
import collections, json, os, re, subprocess, sys

binary, java_dir, listing = sys.argv[1:4]
command = sys.argv[4] if len(sys.argv) > 4 else "validate"
paths = [l.rstrip("\n") for l in open(listing, encoding="utf-8") if l.strip()]
diffs, examples, same, n = collections.Counter(), collections.defaultdict(list), 0, 0
for p in paths:
    name = re.sub(r"^.*?/corpus/", "", p).replace("/", "__") + ".json"
    jp = os.path.join(java_dir, name)
    if not os.path.exists(jp):
        continue
    n += 1
    r = subprocess.run([binary, command, p], capture_output=True, text=True, timeout=300)
    rust = (r.stdout or r.stderr).strip()
    java = open(jp, encoding="utf-8").read().strip()
    if rust == java:
        same += 1
        continue
    a, b = json.loads(java), json.loads(rust)
    if "error" in a or "error" in b:
        key = "error: %s | %s" % (str(a.get("error"))[:60], str(b.get("error"))[:60])
    elif "issues" not in a:
        key = "fields " + ", ".join(f for f in a if a[f] != b.get(f))
    elif len(a["issues"]) != len(b["issues"]):
        ca = collections.Counter(i["code"] for i in a["issues"])
        cb = collections.Counter(i["code"] for i in b["issues"])
        key = "issue count: java-only %s, rust-only %s" % (dict(ca - cb), dict(cb - ca))
    else:
        key = "other"
        for x, y in zip(a["issues"], b["issues"]):
            f = next((f for f in x if x[f] != y.get(f)), None)
            if f:
                key = "field %s (code %s)" % (f, x["code"])
                break
    diffs[key[:200]] += 1
    examples[key[:200]].append(name)
print("compared %d, identical %d" % (n, same))
for k, c in diffs.most_common():
    print("%5d  %s\n       e.g. %s" % (c, k, ", ".join(examples[k][:3])))
