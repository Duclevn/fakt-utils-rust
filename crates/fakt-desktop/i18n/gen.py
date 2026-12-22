#!/usr/bin/env python3
"""Builds ui/i18n/<lang>.js from the Java app's message bundles (messages*.properties).

The window is written in English, with the Java app's English texts. For another language the
window translates what it shows: an English text found in messages.properties becomes the same key's
text in messages_<lang>.properties. A pattern with arguments ({0}, {0,number,integer},
{0,choice,...}) becomes a regular expression over the English rendering, and a template the window
fills in. extra_<lang>.properties holds the texts that only the Rust app shows, keyed by their
English text, and wins over the bundle.

Run: python3 crates/fakt-desktop/i18n/gen.py
"""
import json, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "ui", "i18n")
LANGS = ["fr", "de", "es", "nl"]


def load(path):
    """java.util.Properties.load, for UTF-8 files."""
    out = {}
    if not os.path.exists(path):
        return out
    lines = open(path, encoding="utf-8").read().split("\n")
    i = 0
    while i < len(lines):
        line = lines[i].lstrip()
        i += 1
        if not line or line[0] in "#!":
            continue
        while re.search(r"(?<!\\)(\\\\)*\\$", line) and i < len(lines):
            line = line[:-1] + lines[i].lstrip()
            i += 1
        m = re.match(r"((?:\\.|[^=:\s\\])+)\s*[=:]?\s?(.*)$", line)
        if not m:
            continue
        key, value = unescape(m.group(1)), unescape(m.group(2))
        out[key] = value
    return out


def unescape(s):
    def rep(m):
        c = m.group(1)
        if c.startswith("u"):
            return chr(int(c[1:], 16))
        return {"n": "\n", "t": "\t", "r": "\r", "f": "\f"}.get(c, c)
    return re.sub(r"\\(u[0-9a-fA-F]{4}|.)", rep, s)


def shortcut(text, lang):
    """Messages.shortcut, as on Windows and Linux."""
    shift = {"de": "Umschalt+", "fr": "Maj+", "es": "Mayús+"}.get(lang, "Shift+")
    enter = {"de": "Eingabe", "fr": "Entrée", "es": "Intro"}.get(lang, "Enter")
    return (text.replace("@shortcut@", "Strg+" if lang == "de" else "Ctrl+").replace("@shift@", shift)
            .replace("@enter@", enter).replace("@esc@", "Échap" if lang == "fr" else "Esc"))


def parse(pattern):
    """A MessageFormat pattern as a list of literal strings and argument dicts."""
    parts, buf, i, n = [], "", 0, len(pattern)
    while i < n:
        c = pattern[i]
        if c == "'":
            if i + 1 < n and pattern[i + 1] == "'":
                buf += "'"
                i += 2
                continue
            j = pattern.find("'", i + 1)
            if j < 0:
                buf += pattern[i + 1:]
                break
            buf += pattern[i + 1:j]
            i = j + 1
            continue
        if c == "{":
            depth, j = 1, i + 1
            while j < n and depth:
                depth += {"{": 1, "}": -1}.get(pattern[j], 0)
                j += 1
            body = pattern[i + 1:j - 1]
            if buf:
                parts.append(buf)
                buf = ""
            idx, _, rest = body.partition(",")
            kind, _, style = rest.partition(",")
            arg = {"arg": int(idx.strip()), "kind": kind.strip(), "style": style.strip()}
            if arg["kind"] == "choice":
                arg["choices"] = [[lim, parse(text)] for lim, text in choices(arg["style"])]
            parts.append(arg)
            i = j
            continue
        buf += c
        i += 1
    if buf:
        parts.append(buf)
    return parts


def choices(style):
    out, depth, cur = [], 0, ""
    for c in style:
        if c == "|" and depth == 0:
            out.append(cur)
            cur = ""
            continue
        depth += {"{": 1, "}": -1}.get(c, 0)
        cur += c
    out.append(cur)
    res = []
    for item in out:
        m = re.match(r"\s*([0-9.]+)\s*([#<\u2264])(.*)$", item, re.S)
        lim = float(m.group(1)) + (1e-9 if m.group(2) == "<" else 0)
        res.append([lim, m.group(3)])
    return res


NUM = r"[0-9][0-9,.\u00a0\u202f ]*"


def regex(parts):
    """The English rendering as a regular expression: one group per argument."""
    out = ""
    for p in parts:
        if isinstance(p, str):
            out += re.escape(p)
        elif p["kind"] == "choice":
            alts = [regex_inner(c) for _, c in p["choices"]]
            out += "(" + "|".join(sorted(alts, key=len, reverse=True)) + ")"
        elif p["kind"] == "number":
            out += "(" + NUM + ")"
        else:
            out += "([\\s\\S]+?)"
    return out


def regex_inner(parts):
    out = ""
    for p in parts:
        out += re.escape(p) if isinstance(p, str) else NUM
    return out


def literal_text(parts):
    return "".join(p for p in parts if isinstance(p, str))


def mnemonic(text):
    """A menu's access key: JavaFX's _File is File."""
    return re.sub(r"_(?=\w)", "", text, count=1) if text.count("_") == 1 else text


# Patterns kept although their words are short: "Ln {0}" is the findings table's line column (L. 177 in French).
SHORT_PATTERNS = {"ln.format"}


def compile_lang(lang, base, bundle, extra):
    exact, patterns, same = {}, [], set()
    for key, en in base.items():
        tr = bundle.get(key)
        if tr is None:
            continue
        en_s, tr_s = mnemonic(shortcut(en, "en")), mnemonic(shortcut(tr, lang))
        if "{" not in en_s:
            en_txt, tr_txt = en_s.replace("''", "'").strip(), tr_s.replace("''", "'").strip()
            if en_txt and en_txt != tr_txt:
                exact.setdefault(en_txt, tr_txt)
            elif en_txt:
                same.add(en_txt)
            continue
        ep, tp = parse(en_s), parse(tr_s)
        if key not in SHORT_PATTERNS and len(literal_text(ep).strip()) < 3 and not any(isinstance(p, dict) and p["kind"] == "choice" and all(len(literal_text(c).strip()) >= 3 for _, c in p["choices"]) for p in ep):
            continue  # "{0} {1}" would match everything
        args = [p["arg"] for p in ep if isinstance(p, dict)]
        if len(set(args)) != len(args):
            continue  # the same argument twice: the first group is enough, but keep it simple
        if not exact.get(None):
            pass
        patterns.append({"re": "^" + regex(ep) + "$", "args": args, "en": ep, "tr": tp,
                         "lead": lead(ep)})
    for en, tr in extra.items():
        if en == tr:
            same.add(en)
        else:
            exact[en] = tr
    patterns.sort(key=lambda p: -len(literal_text(p["en"])))
    # The English texts this language writes the same way, so that a check of the page knows them.
    return {"lang": lang, "exact": exact, "patterns": patterns, "same": sorted(same - set(exact))}


def lead(parts):
    """The literal text a matching string starts with, to pick candidates quickly."""
    return parts[0][:6] if parts and isinstance(parts[0], str) else ""


def main():
    base = load(os.path.join(HERE, "messages.properties"))
    os.makedirs(OUT, exist_ok=True)
    for lang in LANGS:
        bundle = load(os.path.join(HERE, f"messages_{lang}.properties"))
        extra = load(os.path.join(HERE, f"extra_{lang}.properties"))
        data = compile_lang(lang, base, bundle, extra)
        # A script, read with the page: the window draws nothing in English first.
        with open(os.path.join(OUT, f"{lang}.js"), "w", encoding="utf-8") as f:
            f.write("// Generated by crates/fakt-desktop/i18n/gen.py from the Java message bundles. Do not edit.\n")
            f.write("window.FAKT_I18N = ")
            json.dump(data, f, ensure_ascii=False, separators=(",", ":"))
            f.write(";\n")
        print(lang, len(data["exact"]), "texts,", len(data["patterns"]), "patterns")


if __name__ == "__main__":
    main()
