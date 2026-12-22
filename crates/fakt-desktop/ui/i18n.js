// Fakt-utils desktop: the window's language (Messages.java in the Java app).
// The window is written in the Java app's English texts. In French, German, Spanish or Dutch every
// text the window shows is looked up in ui/i18n/<lang>.json, made from the Java message bundles by
// crates/fakt-desktop/i18n/gen.py: an exact text, or a pattern with arguments (a file name, a
// count). Data (invoice values, code list rows, rule messages, the XML) stays as it is: an element
// marked data-no-i18n, or inside one, is never translated.
"use strict";

(() => {
  const KEY = "fakt.language";
  const LANGUAGES = ["en", "fr", "de", "es", "nl"];
  const NAMES = { en: "English", fr: "Français", de: "Deutsch", es: "Español", nl: "Nederlands" };
  const stored = (localStorage.getItem(KEY) || "en").toLowerCase();
  const LANG = LANGUAGES.includes(stored) ? stored : "en";
  const ATTRS = ["title", "placeholder", "aria-label"];
  const SKIP = "script, style, textarea, .cm-editor, [data-no-i18n], [contenteditable]";
  let data = null;
  let byLead = new Map();
  let noLead = [];
  const cache = new Map();

  // The language's texts come in a script read with the page, right after this one.
  if (LANG !== "en") document.write(`<script src="i18n/${LANG}.js"></script>`);

  function load() {
    if (data || LANG === "en" || !window.FAKT_I18N) return;
    data = window.FAKT_I18N;
    for (const p of data.patterns) {
      p.regex = new RegExp(p.re);
      if (p.lead) {
        const k = p.lead.slice(0, 3);
        if (!byLead.has(k)) byLead.set(k, []);
        byLead.get(k).push(p);
      } else noLead.push(p);
    }
  }

  const numberFormat = () => new Intl.NumberFormat(LANG === "en" ? "en-US" : LANG, { maximumFractionDigits: 0 });
  const parseNumber = (s) => Number(String(s).replace(/[^0-9]/g, "")) || 0;

  function render(parts, values) {
    let out = "";
    for (const p of parts) {
      if (typeof p === "string") { out += p; continue; }
      const v = values[p.arg];
      if (p.kind === "number") out += numberFormat().format(parseNumber(v));
      else if (p.kind === "choice") {
        const n = parseNumber(v);
        let pick = p.choices[0][1];
        for (const [limit, choice] of p.choices) if (n >= limit) pick = choice;
        out += render(pick.map((q) => (typeof q === "string" ? q : { ...q, arg: p.arg })), values);
      } else out += v;
    }
    return out;
  }

  // An English text in this language; null when it is not one of the app's texts.
  const produced = new Set();

  // A text in this language, also when this language writes it as English does.
  function own(text) {
    return lookup(text) ?? (sameSet().has(String(text).trim()) ? String(text).trim() : null);
  }

  function lookup(text) {
    load();
    if (!data) return null;
    if (produced.has(text)) return null;
    const trimmed = text.trim();
    if (!trimmed || trimmed.length > 2000) return null;
    if (cache.has(trimmed)) return cache.get(trimmed);
    let result = data.exact[trimmed] ?? null;
    // A shortcut alone, as on the Start screen: Strg+O in German.
    if (result == null && /^(?:(?:Ctrl|Shift|Alt)\+)+\S+$|^Esc$|^Enter$/.test(trimmed) && keys(trimmed) !== trimmed) result = keys(trimmed);
    // A name with its shortcut, as in a tooltip: "Save changes (Ctrl+S)".
    if (result == null) {
      const m = /^(.*\S) \(((?:Ctrl|Shift|Alt|F\d+|Enter|Esc)[^()]*)\)$/.exec(trimmed);
      if (m && lookup(m[1]) != null) result = `${lookup(m[1])} (${keys(m[2])})`;
    }
    // A text after a separator dot: "· searched 09:15".
    if (result == null) {
      const m = /^(·\s*)(\S[\s\S]*)$/.exec(trimmed);
      if (m && lookup(m[2]) != null) result = m[1] + lookup(m[2]);
    }
    // A text and its code after a dot: "Services · S1".
    if (result == null) {
      const m = /^(.*\S) · (\S[^·]*)$/.exec(trimmed);
      if (m && own(m[1]) != null) result = `${own(m[1])} · ${m[2]}`;
    }
    // A name with a count, as a tab's accessible label: "Document types (351)".
    if (result == null) {
      const m = /^(.*\S) \((\d[\d,.\u00a0 ]*)\)$/.exec(trimmed);
      if (m && own(m[1]) != null) result = `${own(m[1])} (${m[2]})`;
    }
    // A label and its value, both the app's texts: "Production: Not registered".
    if (result == null) {
      const m = /^([^:\n]{1,60}): ([^\n]{1,120})$/.exec(trimmed);
      if (m && (data.exact[m[1]] != null || data.exact[m[2]] != null)) {
        const a = own(m[1]), b = own(m[2]);
        if (a != null && b != null) result = `${a}${LANG === "fr" ? " : " : ": "}${b}`;
      }
    }
    // A tooltip of several lines: each line on its own.
    if (result == null && trimmed.includes("\n")) {
      const lines = trimmed.split("\n");
      const done = lines.map((l) => (l.trim() ? lookup(l) : null));
      if (done.some((l) => l != null)) result = lines.map((l, i) => done[i] ?? l).join("\n");
    }
    if (result == null && /[A-Za-z]/.test(trimmed)) {
      const candidates = (byLead.get(trimmed.slice(0, 3)) || []).concat(noLead);
      for (const p of candidates) {
        const m = p.regex.exec(trimmed);
        if (!m) continue;
        const values = {};
        p.args.forEach((arg, i) => {
          // An argument that is itself one of the app's texts (Production, Test) is translated too.
          const v = m[i + 1];
          values[arg] = data.exact[v] ?? v;
        });
        result = render(p.tr, values);
        break;
      }
    }
    if (cache.size > 5000) cache.clear();
    cache.set(trimmed, result);
    if (result != null) produced.add(result);
    return result;
  }

  // A shortcut as the Java app writes it in this language (Messages.shortcut).
  function keys(text) {
    const shift = { de: "Umschalt+", fr: "Maj+", es: "Mayús+" }[LANG] || "Shift+";
    const enter = { de: "Eingabe", fr: "Entrée", es: "Intro" }[LANG] || "Enter";
    return String(text).replace(/Ctrl\+/g, LANG === "de" ? "Strg+" : "Ctrl+").replace(/Shift\+/g, shift)
      .replace(/\bEnter\b/g, enter).replace(/\bEsc\b/g, LANG === "fr" ? "Échap" : "Esc");
  }

  function t(text) {
    const r = lookup(String(text ?? ""));
    if (r == null) return String(text ?? "");
    const s = String(text);
    const out = s.match(/^\s*/)[0] + r + s.match(/\s*$/)[0];
    produced.add(out);
    return out;
  }

  function skipped(el) {
    return !el || (el.closest && el.closest(SKIP));
  }

  function translateNode(node) {
    if (node.nodeType === Node.TEXT_NODE) {
      if (skipped(node.parentElement)) return;
      const r = lookup(node.nodeValue);
      if (r != null) node.nodeValue = t(node.nodeValue);
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE || skipped(node)) return;
    translateAttributes(node);
    const walker = document.createTreeWalker(node, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: (n) => (n.nodeType === Node.ELEMENT_NODE && n.matches(SKIP) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    let n = walker.nextNode();
    while (n) {
      if (n.nodeType === Node.TEXT_NODE) {
        const r = lookup(n.nodeValue);
        if (r != null) n.nodeValue = t(n.nodeValue);
      } else translateAttributes(n);
      n = walker.nextNode();
    }
  }

  function translateAttributes(el) {
    for (const a of ATTRS) {
      const v = el.getAttribute(a);
      if (v) {
        const r = lookup(v);
        if (r != null && r !== v) el.setAttribute(a, r);
      }
    }
  }

  function start() {
    load();
    if (!data) return;
    document.documentElement.lang = LANG;
    translateNode(document.body);
    new MutationObserver((records) => {
      for (const r of records) {
        if (r.type === "childList") r.addedNodes.forEach(translateNode);
        else if (r.type === "characterData") translateNode(r.target);
        else if (r.type === "attributes" && !skipped(r.target)) translateAttributes(r.target);
      }
    }).observe(document.body, { childList: true, characterData: true, subtree: true, attributes: true, attributeFilter: ATTRS });
  }

  let same = null;
  const sameSet = () => same || (same = new Set(data ? data.same : []));

  // The texts on the page that are not one of the app's texts (to find what is left in English).
  function untranslated() {
    load();
    const out = new Set();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: (n) => (n.nodeType === Node.ELEMENT_NODE && n.matches(SKIP) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    const check = (v) => {
      const s = String(v || "").trim();
      if (s && /[A-Za-z]{2}/.test(s) && !produced.has(s) && !sameSet().has(s) && lookup(s) == null) out.add(s);
    };
    let n = walker.nextNode();
    while (n) {
      if (n.nodeType === Node.TEXT_NODE) check(n.nodeValue);
      else for (const a of ATTRS) if (n.getAttribute(a)) check(n.getAttribute(a));
      n = walker.nextNode();
    }
    return [...out];
  }

  document.addEventListener("DOMContentLoaded", start);
  window.faktI18n = { LANG, LANGUAGES, NAMES, KEY, t, keys, start, untranslated };
  // Native dialogs and the status bar are written through t() as well.
  window.t = t;
})();
