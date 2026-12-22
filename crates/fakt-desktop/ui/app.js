// Fakt-utils desktop: the window's behaviour. Every action calls a Rust command (src/main.rs).
"use strict";

const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
// Native dialogs speak the window's language too (Messages.text in the Java app).
const tr = (x) => (window.faktI18n ? window.faktI18n.t(x) : x);
const trOptions = (o) => (o && typeof o === "object" ? Object.fromEntries(Object.entries(o).map(([k, v]) => [k, ["title", "okLabel", "cancelLabel"].includes(k) ? tr(v) : v])) : o);
const dialog = {
  ...tauri.dialog,
  ask: (text, options) => tauri.dialog.ask(tr(text), trOptions(options)),
  confirm: (text, options) => tauri.dialog.confirm(tr(text), trOptions(options)),
  message: (text, options) => tauri.dialog.message(tr(text), typeof options === "string" ? tr(options) : trOptions(options)),
};
const $ = (id) => document.getElementById(id);

// The XML editor (CodeMirror 6, ui/vendor/codemirror): highlighting, element folding, line numbers
// with the findings' marks. It is created at the end of this file, once onEdit exists.
let xmlEditor = null;
const state = {
  doc: null,          // what open_invoice returned
  path: "",
  savedXml: "",
  report: null,
  lines: [],          // the line of each finding, in report order (null when unknown)
  stale: false,       // the XML changed since the report
  filter: "all",
  selected: -1,
  validateTimer: 0,
  validateRun: 0,
  profile: "DEFAULT", // Auto, or FRANCE_CTC
  ruleVersion: "",    // "" is the rule set's default version
  tabs: [],           // the opened invoice first, then the outputs made from it (Converted CII, ...)
  active: 0,
};


// ---------------------------------------------------------------------------------------------
// Small helpers

function esc(s) {
  return String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
}

let toastTimer = 0;
function toast(message, isError = false, ms = 4500) {
  const t = $("toast");
  t.textContent = message;
  t.className = "toast" + (isError ? " error" : "");
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), isError ? Math.max(ms, 9000) : ms);
}

function status(message) {
  $("statusMsg").textContent = message || "";
}

// A status message with a report's counts in it (FacturxDesktopApp.validationStatus): `english` holds
// \u0001 where "N errors, N warnings" goes; the errors are red when there are any, the warnings amber when
// they are the worst. An output tab's message starts with the tab's name.
function countsStatus(english, report, tab = null) {
  const e = report?.blockingCount || 0, w = report?.warningCount || 0;
  const count = (n, one, many) => tr(`${n.toLocaleString("en-US")} ${n === 1 ? one : many}`);
  const span = (text, cls) => {
    const s = document.createElement("span");
    s.textContent = text;
    if (cls) s.className = cls;
    return s;
  };
  let [pre, post = ""] = tr(english).split("\u0001");
  if (tab) pre = `${tr(tab.title)}${window.faktI18n?.LANG === "fr" ? " : " : ": "}${pre}`;
  $("statusMsg").replaceChildren(pre, span(count(e, "error", "errors"), e > 0 ? "status-fatal" : ""), ", ",
    span(count(w, "warning", "warnings"), e === 0 && w > 0 ? "status-warning" : ""), post);
}

function xmlText() {
  return xmlEditor.value;
}

function activeTab() {
  return state.tabs[state.active] || null;
}

function isOutput() {
  const tab = activeTab();
  return !!tab && tab.kind === "output";
}

function isDirty() {
  return state.doc !== null && xmlText() !== state.savedXml;
}

// A tab's text, the active one's from the editor.
function tabXml(tab) {
  return tab === activeTab() ? xmlText() : tab.xml;
}

function tabDirty(tab) {
  if (tab.kind === "output") return tab.saved === null || tabXml(tab) !== tab.saved;
  return tabXml(tab) !== (tab === activeTab() ? state.savedXml : tab.saved);
}

function busy(on) {
  document.body.style.cursor = on ? "progress" : "";
}

// ---------------------------------------------------------------------------------------------
// Opening

async function pickAndOpen() {
  if (!(await confirmDiscard())) return;
  const path = await dialog.open({
    multiple: false,
    directory: false,
    filters: [{ name: "Invoices", extensions: ["pdf", "xml", "PDF", "XML"] }],
  });
  if (path) await openPath(Array.isArray(path) ? path[0] : path);
}

async function openPath(path) {
  closePage();
  busy(true);
  status("Opening…");
  try {
    const doc = await invoke("open_invoice", { path });
    // A CDAR message has only the France CTC rules: the profile switches, and the status says so.
    let note = "";
    if (doc.cdar && state.profile !== "FRANCE_CTC") {
      state.profile = "FRANCE_CTC";
      $("profileSelect").value = state.profile;
      note = " Validation profile switched to France CTC because this is a CDAR message.";
    }
    showDocument(doc);
    rememberRecent(doc.source);
    // "Opened <file>." as the Java app announces it.
    status(`Opened ${doc.name}.${note}`);
    window.faktPeppol?.refreshInvoice(doc.source, null);
  } catch (e) {
    status("");
    toast(String(e), true);
  } finally {
    busy(false);
  }
}

async function confirmDiscard() {
  if (!state.tabs.some(tabDirty)) return true;
  const outputs = state.tabs.filter((t) => t.kind === "output" && tabDirty(t)).map((t) => t.title);
  const text = outputs.length && !tabDirty(state.tabs[0])
    ? `${outputs.join(", ")} ${outputs.length === 1 ? "is" : "are"} not saved. Discard ${outputs.length === 1 ? "it" : "them"}?`
    : "The XML has changes that are not saved. Discard them?";
  return await dialog.ask(text, {
    title: "Unsaved changes",
    kind: "warning",
    okLabel: "Discard",
    cancelLabel: "Keep editing",
  });
}

function showDocument(doc) {
  state.ruleVersion = "";
  state.parties = null;
  state.doc = doc;
  state.path = doc.source;
  state.selected = -1;
  state.tabs = [{
    kind: "invoice",
    title: doc.name,
    path: doc.source,
    xml: doc.xml,
    saved: null,
    // A Factur-X file starts on its PDF, a standalone XML on its rendering, whatever showed before (Java's applyLoadedDocument).
    mode: doc.type === "PDF" ? "PDF" : doc.cdar ? "XML" : "RENDERED",
  }];
  state.active = 0;
  pdfCache.original = null;
  pdfCache.rendered.clear();
  $("start").hidden = true;
  $("workspace").hidden = false;
  $("docTitle").hidden = false;
  $("docName").textContent = doc.name;
  $("docFormat").textContent = (doc.summary && doc.summary.profile) || doc.format;
  $("statusPath").textContent = doc.source;
  xmlEditor.value = doc.xml;
  // The editor keeps line ends as LF; compare edits with what it holds, not with the file's bytes.
  state.savedXml = xmlEditor.value;
  xmlEditor.scrollTop = 0;
  ["validateBtn", "validateMenuBtn", "saveXmlBtn"].forEach((id) => ($(id).disabled = false));
  renderOverview(doc.summary, doc);
  setReport(doc.report, false);
  updateDirty();
  updateGutter();
  document.title = `${doc.name} – Fakt-utils`;
  $("convertBtn").disabled = false;
  renderTabs();
  showMode();
  // Opening validates nothing (Java's openDocument): the drawer says "Not validated yet" until the user
  // validates. The rules chosen for the last invoice stay chosen, and the Validate button says which.
  window.faktShell?.refreshValidateLabel();
}

// ---------------------------------------------------------------------------------------------
// Overview

const TYPE_CODES = { "380": "Commercial invoice", "381": "Credit note", "384": "Corrected invoice", "386": "Prepayment invoice", "389": "Self-billed invoice", "751": "Invoice information" };

function renderOverview(s, doc) {
  state.summary = s;
  window.faktShell?.renderOverview();
  return;
  const rows = [
    ["Invoice", s.invoiceId, "big"],
    ["Type", s.typeCode ? `${s.typeCode}${TYPE_CODES[s.typeCode] ? " · " + TYPE_CODES[s.typeCode] : ""}` : ""],
    ["Issued", s.issueDate],
    ["Seller", s.seller],
    ["Buyer", s.buyer],
    ["Total", s.grandTotal ? `${s.grandTotal} ${s.currency}` : "", "big"],
    ["Tax", s.taxTotal ? `${s.taxTotal} ${s.currency}` : ""],
    ["Due", s.duePayable ? `${s.duePayable} ${s.currency}` : ""],
    ["Lines", s.lineCount ? String(s.lineCount) : ""],
    ["Syntax", s.syntax],
    ["Profile", s.profile],
    ["Rules", s.vesId],
    ["Guideline", s.guideline],
  ];
  $("overview").innerHTML = rows
    .filter(([, v]) => v)
    .map(([k, v, cls]) => `<dt>${esc(k)}</dt><dd class="${cls || ""}">${esc(v)}${partyButton(k)}</dd>`)
    .join("");
}

// InvoiceOverview: Seller and Buyer carry a Peppol lookup, or a Directory search for a party
// whose Endpoint ID is no Peppol participant ID but which has a name.
function partyButton(label) {
  const party = (state.parties || []).find((p) => p.party === label);
  if (!party || isOutput()) return "";
  if (party.searchName) {
    return `<button class="ghost small party-btn" data-dir-search="${esc(party.searchName)}" title="Search the Peppol Directory for this name">Search Directory</button>`;
  }
  return `<button class="ghost small party-btn" data-party-lookup="${esc(party.identifier)}" title="${esc(party.tooltip)}" aria-label="Peppol lookup, ${esc(label)}"${party.lookup ? "" : " disabled"}>Peppol lookup</button>`;
}

function setParties(parties) {
  state.parties = parties;
}

$("overview").addEventListener("click", (e) => {
  const lookup = e.target.closest("[data-party-lookup]");
  if (lookup && lookup.dataset.partyLookup) {
    window.faktPeppol.open("lookup");
    window.faktPeppol.lookup(lookup.dataset.partyLookup);
    return;
  }
  const search = e.target.closest("[data-dir-search]");
  if (search) {
    // InvoiceOverview: the name goes into the Peppol field; nothing is sent until Look up is pressed.
    window.faktPeppol.open();
    $("peppolField").value = search.dataset.dirSearch;
    $("peppolField").dispatchEvent(new Event("input"));
    $("peppolField").focus();
  }
});

// ---------------------------------------------------------------------------------------------
// Validation

const SEVERITY_ORDER = { FATAL: 0, ERROR: 1, WARNING: 2, INFO: 3, OK: 4 };

async function setReport(report, stale) {
  if (typeof hideFindingCard === "function") hideFindingCard();
  // No report (an invoice just opened): the drawer says "Not validated yet" with its hint.
  if (!report) {
    ++state.validateRun;
    state.report = null;
    state.stale = false;
    state.selected = -1;
    state.lines = [];
    renderReport();
    updateGutter();
    return;
  }
  if (report.invoice && state.doc) renderOverview(report.invoice, state.doc);
  // The most serious findings first; within a severity, in the order the rules reported them.
  report.issues = report.issues
    .map((issue, i) => ({ issue, i }))
    .sort((a, b) => (SEVERITY_ORDER[a.issue.severity] ?? 5) - (SEVERITY_ORDER[b.issue.severity] ?? 5) || a.i - b.i)
    .map(({ issue }) => issue);
  state.report = report;
  state.stale = stale;
  state.selected = -1;
  const run = ++state.validateRun;
  const locations = report.issues.map((i) => i.location || "");
  let lines = [];
  try {
    lines = await invoke("locate_many", { xml: xmlText(), locations });
  } catch (_) {
    lines = locations.map(() => null);
  }
  if (run !== state.validateRun) return;
  state.lines = lines;
  renderReport();
  updateGutter();
}

// ValidationVerdict.resultParts: "Validation results: passed", "… 2 errors, 1 warning", "… passed with 1 warning".
function renderVerdict() {
  const r = state.report;
  $("copyReport").disabled = !r;
  const v = $("verdict");
  const title = $("drawerTitle");
  const count = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
  if (!r) {
    title.textContent = "Not validated yet";
    v.innerHTML = `<span class="verdict-hint">Validate checks this invoice with the selected rule set</span>`;
    v.className = "verdict";
    return;
  }
  const errors = (r.fatalCount || 0) + (r.errorCount || 0);
  const warnings = r.warningCount || 0;
  if (state.stale) {
    title.textContent = "Validation results: ";
    v.innerHTML = `<span class="verdict-stale">XML changed · Was: ${esc(errors ? `Failed, ${count(errors, "error")}` : warnings ? `Passed with ${count(warnings, "warning")}` : "Passed")}</span>`;
    v.className = "verdict stale";
    return;
  }
  title.textContent = "Validation results: ";
  let html = "";
  if (errors > 0) html += `<span class="verdict-errors">${count(errors, "error")}</span>`;
  else if (warnings === 0) html += `<span class="verdict-passed">passed</span>`;
  if (warnings > 0) html += `${errors > 0 ? ", " : "passed with "}<span class="verdict-warnings">${count(warnings, "warning")}</span>`;
  if (errors > 0 && r.issues.some((i) => i.code === "RULES-NOT-RUN")) html += " (rules not run)";
  v.innerHTML = html;
  v.className = "verdict";
}

function matchesFilter(issue) {
  switch (state.filter) {
    case "blocking": return issue.blocking;
    case "all": return true;
    default: return issue.severity === state.filter;
  }
}

function renderReport() {
  renderVerdict();
  const r = state.report;
  const rs = r && r.ruleSet;
  const pick = !!rs && rs.versions.length > 1;
  $("ruleSet").textContent = rs && !pick ? `${rs.name} (${rs.id})` : "";
  $("ruleSet").title = rs ? `${tr("Default version")} ${rs.defaultVersion}; ${tr("registered")}: ${rs.versions.join(", ")}` : "";
  $("versionGroup").hidden = !pick;
  if (pick) {
    // ValidationScreen: the list names the versions; the label says when the rules are not the default.
    $("versionSelect").innerHTML = rs.options
      .map((o) => {
        const mark = o.label.slice(o.name.length).trim();
        return `<option value="${esc(o.version)}"${o.version === rs.version ? " selected" : ""} data-no-i18n>${esc(o.name)}${mark ? ` ${esc(tr(mark))}` : ""}</option>`;
      })
      .join("");
    const selected = rs.options.find((o) => o.version === rs.version);
    $("versionSelect").title = `Choose which version of the validation rules to check against\n${selected ? selected.label : ""}`;
    $("versionLabel").textContent = rs.defaultUsed ? "Rule set" : rs.olderThanDefault ? "Rule set (older)" : "Rule set (newer)";
    $("versionGroup").classList.toggle("older", !rs.defaultUsed);
  }
  const list = $("findings");
  if (!r) {
    list.innerHTML = "";
    return;
  }
  // ValidationScreen: a table (Code, Message, Element, Line), grouped by validation set, filtered by set.
  // Grouped, and filtered by set, only when the errors and warnings come from several sets
  // (ValidationUiPresentation.severalSets over the actionable findings).
  const sets = [...new Set(r.issues.filter((i) => i.blocking || i.severity === "WARNING").map((i) => i.set))];
  const grouped = sets.length > 1;
  const sel = $("setFilter");
  const chosen = sets.includes(state.setFilter) ? state.setFilter : "";
  sel.innerHTML = `<option value="">All sets</option>` + sets.map((t) => `<option${t === chosen ? " selected" : ""}>${esc(t)}</option>`).join("");
  sel.hidden = sets.length < 2 || !$("drawer").classList.contains("open");
  // Notes (INFO) about the run itself stay out of the list, as in the Java table.
  const items = r.issues.map((issue, i) => ({ issue, i })).filter(({ issue }) => issue.severity !== "INFO" && matchesFilter(issue) && (!chosen || issue.set === chosen));
  if (items.length === 0) {
    list.innerHTML = `<li class="findings-empty">${r.issues.some((i) => i.severity !== "INFO") ? "No findings match this filter." : `${icon("CHECK_ICON", 16, "ok-glyph")} No errors or warnings.`}</li>`;
    return;
  }
  const count = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;
  const sevIcon = (s) => s === "ERROR" || s === "FATAL_ERROR" || s === "FATAL" ? icon("ERROR_ICON", 16, "sev-error") : s === "WARNING" ? icon("WARNING_ICON", 16, "sev-warning") : icon("INFO_ICON", 16, "sev-info");
  let html = `<li class="findings-header"><span></span><span>Code</span><span>Message</span><span>Element</span><span class="ln">Line</span></li>`;
  for (const set of [...new Set([...sets, ...items.map(({ issue }) => issue.set)])]) {
    const group = items.filter(({ issue }) => issue.set === set);
    if (!group.length) continue;
    const errors = group.filter(({ issue }) => issue.blocking).length;
    const warnings = group.filter(({ issue }) => issue.severity === "WARNING").length;
    const parts = [errors ? count(errors, "error") : "", warnings ? count(warnings, "warning") : ""].filter(Boolean);
    if (grouped) html += `<li class="findings-group"><span>${esc(set)}</span>${parts.length ? ` · ${parts.map((p) => `<span>${esc(p)}</span>`).join(", ")}` : ""}</li>`;
    html += group.map(({ issue, i }) => {
      const line = state.lines[i];
      // The finding itself is the validator's text and stays as it is, as in the Java app.
      return `<li class="finding${i === state.selected ? " selected" : ""}" data-index="${i}" tabindex="0" title="${esc(issue.copyText)}" data-no-i18n>
        ${sevIcon(issue.severity)}<span class="code">${esc(issue.code)}</span><span class="msg">${esc(cleanMessage(issue))}</span><span class="element">${esc(elementOf(issue))}</span><span class="ln">${line ? esc(tr(`Ln ${line[0]}`)) : ""}</span>
      </li>`;
    }).join("");
  }
  list.innerHTML = html;
}

// The term table of BtPathTable: each term by id, and the terms at each path of the three syntaxes.
let btTable = null;
fetch("en16931-bt-paths.json").then((r) => r.json()).then((j) => {
  btTable = { terms: j.terms, byPath: new Map() };
  for (const [id, t] of Object.entries(j.terms)) {
    for (const p of [t.cii, t.ubl, t.ublCreditNote || (t.ubl && t.ubl.replace(/^\/Invoice\//, "/CreditNote/"))]) {
      if (!p) continue;
      const key = p.split("/").filter(Boolean).map((x) => x.replace(/^[\w.-]+:/, "")).join("/");
      const list = btTable.byPath.get(key) || [];
      if (!list.includes(id)) list.push(id);
      btTable.byPath.set(key, list);
    }
  }
  if (state.report) renderReport();
}).catch(() => {});
// ValidationScreen.elementOf: the business term the finding is about (BtPathTable.termOf by the rule ID
// or message, else FindingTarget's term at the element's path), with " · @attribute" when the test looks
// at one attribute; without a term, the last two steps of the path (FindingTarget.breadcrumb).
function isXPath(location) {
  return typeof location === "string" && location.trim().startsWith("/");
}

function termName(id) {
  const t = btTable && btTable.terms[id];
  if (!t) return "";
  return t.name ? `${id} ${t.name}` : id;
}

function onlyTerm(text) {
  const ids = [...new Set([...(text || "").matchAll(/(?<![A-Za-z0-9])BT-(\d{1,3})(?!\d)/g)].map((m) => `BT-${m[1]}`))];
  return ids.length === 1 ? ids[0] : null;
}

// BtPathTable.termOf: by id in the rule ID, then in the message, then by one term's English name.
function termOfText(code, message) {
  const byId = onlyTerm(code) || onlyTerm(message);
  if (byId || !message || !btTable) return byId;
  const text = message.toLowerCase();
  const words = (name) => {
    let from = 0;
    for (;;) {
      const at = text.indexOf(name, from);
      if (at < 0) return false;
      const end = at + name.length;
      const starts = at === 0 || !/[\p{L}\p{N}]/u.test(text[at - 1]);
      const ends = end === text.length || !/[\p{L}\p{N}]/u.test(text[end]);
      if (starts && ends) return true;
      from = at + 1;
    }
  };
  let found = Object.entries(btTable.terms).filter(([, t]) => t.name && t.name.length >= 6 && words(t.name.toLowerCase()));
  found = found.filter(([id, t]) => !found.some(([o, ot]) => o !== id && ot.name.length > t.name.length && ot.name.toLowerCase().includes(t.name.toLowerCase())));
  return found.length === 1 ? found[0][0] : null;
}

// FindingTarget.of: the path's local names, its last two steps as shown, and the one attribute.
function findingTarget(issue) {
  const location = issue.location || "";
  if (!isXPath(location)) return null;
  const names = [], display = [];
  let attribute = "";
  for (const step of location.trim().replace(/\[[^\]]*\]/g, "").split("/")) {
    if (!step.trim()) continue;
    if (step.startsWith("@")) { attribute = step.slice(1); continue; }
    const colon = step.indexOf(":");
    names.push(colon >= 0 ? step.slice(colon + 1) : step);
    display.push(step.startsWith("*:") ? step.slice(2) : step.startsWith(":") ? step.slice(1) : step);
  }
  if (!names.length) return null;
  if (!attribute && issue.test) {
    const found = new Set([...issue.test.matchAll(/@([A-Za-z_][\w.-]*)/g)].map((m) => m[1]));
    if (found.size === 1) attribute = [...found][0];
  }
  const ids = btTable ? btTable.byPath.get(names.join("/")) : null;
  return { crumbs: display.slice(-2), attribute, term: ids && ids.length === 1 ? termName(ids[0]) : "" };
}

function elementOf(issue) {
  const named = termOfText(issue.code, issue.message);
  const target = findingTarget(issue);
  const term = (named && termName(named)) || (target ? target.term : "");
  if (!target) return "—";
  if (!term) return [...target.crumbs, ...(target.attribute ? [`@${target.attribute}`] : [])].join(" › ");
  return target.attribute ? `${term} · @${target.attribute}` : term;
}

// ValidationUiPresentation.cleanMessage: one line, without a leading "[rule]-" or "rule :" that only
// repeats the rule ID beside it. Copied findings keep the validator's text.
function cleanMessage(issue) {
  let message = issue.message || "";
  const code = (issue.code || "").trim();
  if (code) {
    const prefix = `[${code}]`;
    if (message.startsWith(prefix)) {
      let rest = message.slice(prefix.length).trimStart();
      if (rest.startsWith("-")) rest = rest.slice(1).trimStart();
      if (rest) message = rest;
    }
  }
  message = message.replace(/\s+/g, " ").trim();
  if (!code) return message;
  const normalize = (id) => id.trim().replace(/[/\s]+/g, "_").toUpperCase();
  const m = /^([A-Za-z][\w-]*(?:[/_][\w-]+)*)\s*:\s+(?=\S)/.exec(message);
  if (m) {
    const prefix = normalize(m[1]), id = normalize(code);
    if (prefix === id || id.startsWith(prefix + "_") || prefix.startsWith(id + "_")) {
      const rest = message.slice(m[0].length);
      return rest || message;
    }
  }
  return message;
}

// Alt+L opens the language menu (TopBar.openLanguageMenu), wherever the focus is: the XML editor's own
// keys come after it.
document.addEventListener("keydown", (e) => {
  if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (e.code === "KeyL" || e.key.toLowerCase() === "l")) {
    e.preventDefault();
    e.stopPropagation();
    if ($("langMenu").hidden) toggleMenu($("langBtn"), $("langMenu"));
  }
}, true);

// The finding `delta` rows from the selected one in the table as shown; with none selected, F8 starts at
// the first and Shift+F8 at the last.
function stepFinding(delta) {
  const rows = [...document.querySelectorAll("#findings .finding")];
  if (!rows.length) return false;
  const current = rows.findIndex((r) => Number(r.dataset.index) === state.selected);
  const next = current < 0 ? (delta > 0 ? 0 : rows.length - 1) : (current + delta + rows.length) % rows.length;
  if (!$("drawer").classList.contains("open")) window.faktShell?.setDrawer(true);
  selectFinding(Number(rows[next].dataset.index));
  rows[next].scrollIntoView({ block: "nearest" });
  return true;
}

function selectFinding(index) {
  if (activeTab() && activeTab().mode !== "XML") setMode("XML");
  state.selected = index;
  for (const el of document.querySelectorAll(".finding")) {
    el.classList.toggle("selected", Number(el.dataset.index) === index);
  }
  const line = state.lines[index];
  // The editor follows to the line, but the focus stays in the findings table, as in Java: Ctrl+C there
  // copies the finding, not the XML line.
  const keep = document.activeElement;
  if (line) goToLine(line[0], line[1]);
  showFindingCard(index);
  if (keep && keep !== document.body && keep.closest && keep.closest("#findings, #drawer")) keep.focus({ preventScroll: true });
}

async function validateNow() {
  if (!state.doc) return;
  clearTimeout(state.validateTimer);
  busy(true);
  status("Validating…");
  try {
    const report = isDirty() || isOutput()
      ? await invoke("validate_text", { path: state.path, xml: xmlText(), ...ruleArgs() })
      : await invoke("validate_file", { path: state.path, ...ruleArgs() });
    await setReport(report, false);
    if (report && (report.blockingCount > 0 || report.warningCount > 0)) window.faktShell?.setDrawer(true);
    // "Auto validation finished: 0 errors, 2 warnings." (validation.finished.format)
    countsStatus(`${state.profile === "FRANCE_CTC" ? "France CTC" : "Auto"} validation finished: \u0001.`, report, isOutput() ? activeTab() : null);
  } catch (e) {
    toast(String(e), true);
    status("");
  } finally {
    busy(false);
  }
}

function ruleArgs() {
  return { ruleSetVersion: state.ruleVersion || null, profile: state.profile };
}

// After an edit, check the XML again once typing pauses.
function scheduleValidation() {
  state.stale = true;
  renderVerdict();
  clearTimeout(state.validateTimer);
  state.validateTimer = setTimeout(async () => {
    const xml = xmlText();
    try {
      const report = await invoke("validate_text", { path: state.path, xml, ...ruleArgs() });
      if (xml === xmlText()) await setReport(report, false);
    } catch (_) {
      /* the next edit or Validate tries again */
    }
  }, 900);
}

// ---------------------------------------------------------------------------------------------
// Saving

// Save validation (FacturxDesktopApp.saveInvoiceToTarget and continueSaveAfterValidation): the XML is
// checked with the Auto rules first. With errors, the report goes to the drawer and the user chooses
// Review findings, Save anyway or Cancel. Returns { allowInvalid } to go on, or null to stop.
async function checkBeforeSave(path, xml) {
  status("Validating edited XML...");
  const report = await invoke("validate_text", { path, xml, ruleSetVersion: null, profile: "DEFAULT" });
  if (!report.blockingCount) return { allowInvalid: false };
  await setReport(report, false);
  countsStatus("Save validation found issues: \u0001.", report);
  const count = (n, one, many) => tr(`${n.toLocaleString("en-US")} ${n === 1 ? one : many}`);
  const colon = window.faktI18n?.LANG === "fr" ? " : " : ": ";
  const summary = `${count(report.blockingCount, "error", "errors")}, ${count(report.warningCount || 0, "warning", "warnings")}`;
  // ValidationUiPresentation.perSetCounts: each validation set with errors or warnings, one a line.
  const perSet = [...new Set(report.issues.map((i) => i.set))].map((set) => {
    const of = report.issues.filter((i) => i.set === set);
    const e = of.filter((i) => i.blocking).length, w = of.filter((i) => i.severity === "WARNING").length;
    if (!e && !w) return null;
    const counts = e ? `${count(e, "error", "errors")}${w ? `, ${count(w, "warning", "warnings")}` : ""}` : count(w, "warning", "warnings");
    return `${tr(set)}${colon}${counts}`;
  }).filter(Boolean).join("\n");
  const guidance = state.doc.type === "PDF"
    ? "Saving anyway allows XML schema, profile, or business-rule findings. The embedded XML must still be readable and the Factur-X attachment, XMP, PDF/A-3, and other PDF safety checks must pass."
    : "Saving anyway writes the edited standalone XML even when its syntax, schema, profile, or business-rule validation reports findings. Use this low-level option only when you intentionally need an invalid XML file for testing.";
  const buttons = { yes: tr("Review findings"), no: tr("Save anyway"), cancel: tr("Cancel") };
  const choice = await tauri.dialog.message(
    `${tr("Validation found \u0001.").replace("\u0001", summary)}\n\n${perSet}\n\n${tr(guidance)}`,
    { title: tr("Save invalid invoice?"), kind: "warning", buttons });
  if (choice === "Yes" || choice === buttons.yes) {
    window.faktShell?.setDrawer(true);
    return null;
  }
  return choice === "No" || choice === buttons.no ? { allowInvalid: true } : null;
}

async function save() {
  if (isOutput()) return saveOutput();
  if (!state.doc || !isDirty()) return;
  // Save writes into the invoice's own file: ask first (FacturxDesktopApp.chooseInvoiceSaveTarget).
  const replace = await dialog.ask(
    `${tr("Replace the original invoice?")}\n\n${tr("Saving replaces the invoice XML in this file. No backup is created. To keep the original, choose Cancel, then File > Save as")}`,
    { title: "Save invoice", kind: "warning", okLabel: "Save changes", cancelLabel: "Cancel" });
  if (!replace) return;
  busy(true);
  try {
    const xml = xmlText();
    const check = await checkBeforeSave(state.path, xml);
    if (!check) return;
    status("Saving invoice...");
    const result = await invoke("save_invoice", { path: state.path, xml, allowInvalid: check.allowInvalid });
    state.savedXml = xml;
    await setReport(result.report, false);
    updateDirty();
    // A save can change the container (a ZUGFeRD PDF is written as Factur-X): read it again.
    try {
      const doc = await invoke("open_invoice", { path: state.path });
      $("docFormat").textContent = (doc.summary && doc.summary.profile) || doc.format;
      state.doc = Object.assign(state.doc, { format: doc.format, summary: doc.summary });
      renderOverview(doc.summary, doc);
    } catch (_) {
      /* the save itself succeeded */
    }
    pdfCache.original = null;
    if (activeTab() && activeTab().mode === "PDF") showMode();
    // "Saved invoice.pdf. 0 errors, 1 warning." (saved.format)
    countsStatus(`Saved ${state.doc.name}. \u0001.`, result.report);
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: "Save failed", kind: "error" });
  } finally {
    busy(false);
  }
}

async function saveXmlAs() {
  if (!state.doc) return;
  const base = selectedSourceName().replace(/\.(pdf|xml)$/i, "");
  const path = await dialog.save({
    defaultPath: `${base}.xml`,
    filters: [{ name: "XML", extensions: ["xml"] }],
  });
  if (!path) return;
  if (path === state.path) {
    toast("That is the invoice itself. Use Save to write into it.", true);
    return;
  }
  try {
    const wrote = await invoke("save_xml_as", { path, xml: xmlText() });
    status(`Saved ${baseName(wrote)}.`);
  } catch (e) {
    toast(String(e), true);
  }
}

function updateDirty() {
  const tab = activeTab();
  const dirty = tab ? tabDirty(tab) : false;
  $("dirtyMark").hidden = !dirty;
  $("docState").textContent = tab ? (dirty ? "Unsaved" : "Saved") : "";
  $("docState").classList.toggle("document-unsaved", dirty);
  $("saveBtn").disabled = !tab || (!isOutput() && !dirty);
  $("saveBtn").dataset.can = $("saveBtn").disabled ? "0" : "1";
  // A converted output, as Java's generated tab: Save as, and where it came from.
  const output = !!tab && tab.kind === "output";
  const save = $("xmlSave");
  const saveName = output ? "Save as" : "Save";
  if (save.dataset.name !== saveName) {
    save.dataset.name = saveName;
    save.lastChild.textContent = tr(saveName);
    save.title = tr(output ? "Save as" : "Save changes (Ctrl+S)");
  }
  const from = output ? (tab.syntax === "UBL" ? "CII" : "UBL") : "";
  $("convertedFrom").hidden = !output;
  if (output) {
    $("convertedFrom").firstChild.textContent = tr(`Converted from ${from}`);
    $("convertedFrom").title = tr(`Converted from the current ${from} invoice. Output syntax: ${tab.syntax}. The first save asks for a file and later saves update it; the original invoice is not changed.`);
  }

  if (tab) {
    const el = document.querySelector(`#docTabs [data-tab="${state.active}"] .tab-dirty`);
    if (el) el.hidden = !dirty;
  }
}

// ---------------------------------------------------------------------------------------------
// The editor

function updateGutter() {
  const marks = new Map();
  if (state.report && !state.stale) {
    state.report.issues.forEach((issue, i) => {
      const line = state.lines[i];
      if (!line) return;
      const cls = issue.blocking ? "mark-error" : issue.severity === "WARNING" ? "mark-warning" : "";
      if (cls && marks.get(line[0]) !== "mark-error") marks.set(line[0], cls);
    });
  }
  xmlEditor.setMarks(marks);
}

function syncGutter() {
  /* the editor keeps its own line numbers in step */
}

function goToLine(line, column = 1) {
  xmlEditor.goToLine(line, column);
  updateCursor();
}

function updateCursor() {
  const [line, col] = xmlEditor.cursorLineColumn();
  $("cursorPos").textContent = state.doc ? `Ln ${line}, Col ${col}` : "";
}


// ---------------------------------------------------------------------------------------------
// Find

const find = { matches: [], index: -1 };

function openFind(replace = false) {
  if (!state.doc) return;
  if (activeTab() && activeTab().mode !== "XML") setMode("XML");
  $("findBar").hidden = false;
  for (const id of ["replaceInput", "replaceOne", "replaceAll"]) $(id).hidden = !replace;
  const ta = xmlEditor;
  const sel = ta.value.slice(ta.selectionStart, ta.selectionEnd);
  if (sel && !sel.includes("\n")) $("findInput").value = sel;
  $("findInput").focus();
  $("findInput").select();
  runFind();
}

function runFind() {
  const q = $("findInput").value.toLowerCase();
  const text = xmlText().toLowerCase();
  find.matches = [];
  if (q) for (let i = text.indexOf(q); i >= 0; i = text.indexOf(q, i + q.length)) find.matches.push(i);
  find.index = -1;
  $("findCount").textContent = q ? `${find.matches.length} found` : "";
}

function stepFind(dir) {
  if (!find.matches.length) return;
  find.index = (find.index + dir + find.matches.length) % find.matches.length;
  const at = find.matches[find.index];
  xmlEditor.setSelectionRange(at, at + $("findInput").value.length);
  $("findCount").textContent = `${find.index + 1} of ${find.matches.length}`;
}


// ---------------------------------------------------------------------------------------------
// Tabs: the opened invoice and the outputs made from it, as in the Java app. Each keeps its own
// text, findings and view; switching stashes the active one's.

function stash() {
  const tab = activeTab();
  if (!tab) return;
  tab.xml = xmlText();
  tab.saved = tab.kind === "invoice" ? state.savedXml : tab.saved;
  tab.report = state.report;
  tab.lines = state.lines;
  tab.stale = state.stale;
  tab.scroll = xmlEditor.scrollTop;
}

async function selectTab(index) {
  if (typeof hideFindingCard === "function") hideFindingCard();
  if (index === state.active || !state.tabs[index]) return;
  clearTimeout(state.validateTimer);
  stash();
  state.active = index;
  const tab = activeTab();
  xmlEditor.value = tab.xml;
  state.savedXml = tab.kind === "invoice" ? tab.saved : tab.saved ?? "";
  state.path = tab.path || tab.suggestedPath;
  state.selected = -1;
  state.validateRun++;
  state.report = tab.report || null;
  state.lines = tab.lines || [];
  state.stale = !!tab.stale;
  if (tab.report && tab.report.invoice) renderOverview(tab.report.invoice, state.doc);
  else renderOverview(state.doc.summary, state.doc);
  renderReport();
  updateGutter();
  xmlEditor.scrollTop = tab.scroll || 0;
  syncGutter();
  updateDirty();
  renderTabs();
  showMode();
}

// The document row's tabs: the invoice's file, then each generated output (FacturxDesktopApp.documentRow).
function renderTabs() {
  const box = $("docTabs");
  box.classList.toggle("many", state.tabs.length > 1);
  box.innerHTML = state.tabs
    .map((tab, i) => `<div class="doc-tab${i === state.active ? " active" : ""}" data-tab="${i}" role="tab" aria-selected="${i === state.active}">
        <button class="doc-tab-select" tabindex="0">${icon("INVOICE_ICON", 16)}<span class="tab-name" data-no-i18n>${esc(tab.kind === "invoice" && state.doc ? state.doc.name : tab.title)}</span><span class="tab-dirty" title="Unsaved"${tabDirty(tab) ? "" : " hidden"}>●</span></button>
        ${tab.kind === "output" ? `<button class="tab-close quiet-button icon" title="Close this tab" data-close="${i}">${icon("CLOSE_ICON", 14)}</button>` : ""}
      </div>`)
    .join("");
}

async function closeTab(index) {
  const tab = state.tabs[index];
  if (!tab || tab.kind !== "output") return;
  if (tabDirty(tab)) {
    const ok = await dialog.ask(`${tab.title} is not saved. Close it anyway?`, {
      title: "Close tab", kind: "warning", okLabel: "Close", cancelLabel: "Keep it",
    });
    if (!ok) return;
  }
  if (index === state.active) {
    await selectTab(0);
  }
  state.tabs.splice(index, 1);
  if (state.active > index) state.active--;
  renderTabs();
}

function addOutputTab(result) {
  stash();
  state.tabs.push({
    kind: "output",
    title: result.title,
    xml: result.xml,
    saved: null,
    path: "",
    suggestedPath: result.suggestedPath,
    syntax: result.syntax,
    mode: "XML",
  });
  // A second result of the same kind gets a number, as the Java tabs do.
  const same = state.tabs.filter((t) => t.title === result.title || t.title.startsWith(result.title + " ("));
  if (same.length > 1) state.tabs[state.tabs.length - 1].title = `${result.title} (${same.length})`;
  const index = state.tabs.length - 1;
  state.active = -1;
  return selectTab(index);
}

async function saveOutput() {
  const tab = activeTab();
  const target = tab.path || tab.suggestedPath;
  const path = await dialog.save({ defaultPath: target, filters: [{ name: "XML", extensions: ["xml"] }] });
  if (!path) return;
  if (state.tabs.some((t) => t !== tab && t.path && samePath(t.path, path))) {
    toast("Choose another file name: that file is open in Fakt-utils, and a copy is never saved over it.", true);
    return;
  }
  try {
    const xml = xmlText();
    const wrote = await invoke("save_xml_as", { path, xml });
    tab.path = wrote;
    rememberRecent(wrote);
    tab.saved = xml;
    state.savedXml = xml;
    state.path = wrote;
    updateDirty();
    status(`Saved ${baseName(wrote)}.`);
  } catch (e) {
    toast(String(e), true);
  }
}

function baseName(path) {
  return String(path).split(/[\\/]/).pop();
}

function samePath(a, b) {
  const norm = (p) => String(p).replace(/\\/g, "/").replace(/\/+$/, "");
  return navigator.platform.startsWith("Win") ? norm(a).toLowerCase() === norm(b).toLowerCase() : norm(a) === norm(b);
}

// ---------------------------------------------------------------------------------------------
// Views: the original PDF, the XML, and the invoice drawn from its XML.

const pdfCache = { original: null, rendered: new Map(), stale: false };

function availableModes() {
  const tab = activeTab();
  if (!tab) return [];
  const pdf = tab.kind === "invoice" && state.doc && state.doc.type === "PDF";
  return (pdf ? ["PDF"] : []).concat(["XML", "RENDERED"]);
}

function setMode(mode) {
  const tab = activeTab();
  if (!tab || !availableModes().includes(mode)) return;
  tab.mode = mode;
  showMode();
}

async function showMode() {
  if (typeof hideFindingCard === "function" && activeTab()?.mode !== "XML") hideFindingCard();
  const tab = activeTab();
  if (!tab) return;
  const modes = availableModes();
  if (!modes.includes(tab.mode)) tab.mode = "XML";
  for (const b of document.querySelectorAll("#views button")) {
    b.hidden = !modes.includes(b.dataset.mode);
    b.classList.toggle("active", b.dataset.mode === tab.mode);
    b.setAttribute("aria-selected", String(b.dataset.mode === tab.mode));
  }
  const xml = tab.mode === "XML";
  $("editorView").hidden = !xml;
  $("pdfView").hidden = xml;
  document.querySelector(".xml-tools").hidden = !xml;
  document.querySelector(".pdf-tools").hidden = xml;
  $("renderMoreWrap").hidden = tab.mode !== "RENDERED";
  if (xml) return;
  if (tab.mode === "PDF") {
    try {
      if (!pdfCache.original) pdfCache.original = await invoke("read_pdf", { path: state.doc.source });
      if (activeTab() === tab && tab.mode === "PDF") await window.faktViewer.show(pdfCache.original.slice(0));
    } catch (e) {
      window.faktViewer.clear(String(e));
    }
    return;
  }
  await visualize(tab);
}

async function visualize(tab) {
  const xml = tabXml(tab);
  let bytes = pdfCache.rendered.get(xml);
  if (!bytes) {
    window.faktViewer.clear("Visualizing invoice…");
    busy(true);
    status("Visualizing invoice…");
    try {
      bytes = await invoke("visualize", { xml });
      pdfCache.rendered.clear();
      pdfCache.rendered.set(xml, bytes);
      status("Rendered the invoice from its XML.");
    } catch (e) {
      status("");
      if (activeTab() === tab && tab.mode === "RENDERED") window.faktViewer.clear(`Visualize failed: ${e}`);
      return;
    } finally {
      busy(false);
    }
  }
  if (activeTab() === tab && tab.mode === "RENDERED") await window.faktViewer.show(bytes.slice(0));
}

// Save PDF as on the Visualize tab (FacturxDesktopApp.saveVisualizationAs): the rendering as the viewer
// shows it, into a file beside the invoice named <invoice>-visualization.pdf.
async function saveVisualizationAs() {
  const tab = activeTab();
  if (!tab || !pdfCache.rendered.size) return;
  const xml = [...pdfCache.rendered.keys()][0];
  const source = state.doc ? state.doc.source : "";
  const stem = source ? baseName(source).replace(/\.[^.]+$/, "") : "invoice";
  const folder = source ? folderOf(source) : "";
  const path = await dialog.save({
    title: tr("Save PDF visualization"),
    defaultPath: folder ? `${folder}/${stem}-visualization.pdf` : `${stem}-visualization.pdf`,
    filters: [{ name: tr("PDF files"), extensions: ["pdf"] }],
  });
  if (!path) return;
  if (openFiles().some((p) => samePath(p, path)) || (state.doc && samePath(state.doc.source, path))) {
    await dialog.message("Choose another file name: that file is open in Fakt-utils, and a copy is never saved over it.", { title: "Save visualization failed", kind: "error" });
    return;
  }
  busy(true);
  status("Saving PDF visualization...");
  try {
    const name = await invoke("save_visualization", { path, xml });
    status(`Saved PDF visualization as ${name}.`);
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: "Save visualization failed", kind: "error" });
  } finally {
    busy(false);
  }
}

// Repair PDF container (FacturxDesktopApp.repairPdfContainer): the Factur-X PDF saved again into a new file,
// its XMP and attachment metadata rebuilt; the original stays as it is, and the repaired copy opens.
async function repairPdfContainer() {
  if (!state.doc || state.doc.type !== "PDF") return;
  if (state.tabs.some(tabDirty)) {
    await dialog.message("Save or discard the XML editor changes before repairing the PDF container.", { title: "Repair unavailable", kind: "error" });
    return;
  }
  const name = baseName(state.doc.source);
  const dot = name.lastIndexOf(".");
  const path = await dialog.save({
    title: tr("Save repaired Factur-X PDF"),
    defaultPath: `${folderOf(state.doc.source)}/${dot > 0 ? `${name.slice(0, dot)}-repaired${name.slice(dot)}` : `${name}-repaired.pdf`}`,
    filters: [{ name: tr("PDF invoice"), extensions: ["pdf"] }],
  });
  if (!path) return;
  if (samePath(path, state.doc.source)) {
    await dialog.message("PDF repair creates a separate copy so the original invoice remains unchanged.", { title: "Choose a new output file", kind: "error" });
    return;
  }
  const go = await dialog.ask(
    `${tr("Rebuild the hybrid PDF container?")}\n\n${tr(`The app will preserve the embedded invoice XML, rebuild the Factur-X XMP and attachment metadata, validate the staged PDF, and write the repaired copy to:\n\n${path}`)}`,
    { title: "Repair Factur-X PDF", kind: "info", okLabel: "Create repaired copy", cancelLabel: "Cancel" });
  if (!go) return;
  busy(true);
  try {
    const check = await checkBeforeSave(state.doc.source, xmlText());
    if (!check) return;
    status("Saving invoice...");
    const result = await invoke("repair_pdf", { source: state.doc.source, target: path, xml: xmlText(), allowInvalid: check.allowInvalid });
    busy(false);
    rememberRecent(result.wrote);
    await openPath(result.wrote);
    // The drawer shows the save's report, as after Save (showSaveReport).
    if (state.path && samePath(state.path, result.wrote)) await setReport(result.report, false);
    countsStatus(`Saved ${baseName(result.wrote)}. \u0001.`, result.report);
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: "Save failed", kind: "error" });
  } finally {
    busy(false);
  }
}

// ---------------------------------------------------------------------------------------------
// Print (Ctrl+P): the original PDF or the visualization, as the Java printReason / printDocument.

function printReason() {
  const tab = activeTab();
  if (!state.doc || !tab) return "Open a PDF first";
  if (window.faktViewer.isPrinting()) return "Please wait";
  if (tab.mode === "XML") return "Select Original PDF or Visualize from XML";
  if (!window.faktViewer.hasDocument()) return tab.mode === "PDF" ? "Open a PDF first" : "Create a visualization first";
  return null;
}

async function printDocument() {
  const reason = printReason();
  if (reason) {
    status(`${reason}.`);
    return;
  }
  busy(true);
  status("Printing...");
  try {
    await window.faktViewer.print();
    status("");
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: "Print failed", kind: "error" });
  } finally {
    busy(false);
  }
}
$("printButton").addEventListener("click", printDocument);

// ---------------------------------------------------------------------------------------------
// Menus: Convert and Tools. An item that cannot run now says why, as the Java menu items do.

let reasons = {};

async function refreshReasons() {
  const tab = activeTab();
  if (!tab) {
    reasons = {};
    return;
  }
  try {
    reasons = await invoke("conversion_state", {
      xml: xmlText(),
      output: tab.kind === "output",
      pdfSource: !!state.doc && state.doc.type === "PDF",
    });
  } catch (_) {
    reasons = {};
  }
}

const NO_INVOICE = "open an invoice first";

function describeItems(menu) {
  for (const item of menu.querySelectorAll("[data-action]")) {
    const action = item.dataset.action;
    let reason = null;
    if (["peppol", "testInvoice", "codeLists", "about", "updates", "open", "palette", "exit"].includes(action) || action.startsWith("lang:")) reason = null;
    else if (action === "save") reason = !state.doc ? "Open an invoice first" : ($("saveBtn").dataset.can === "1" ? null : "There are no unsaved changes");
    else if (action === "saveAs" || action === "closeInvoice") reason = state.doc ? null : "Open an invoice first";
    else if (action.startsWith("profile:")) reason = null;
    else if (["copyFinding", "repairPdf", "renderAgain", "saveVisualization"].includes(action)) {
      // These items are only on or off, as the Java menu items bound to their buttons (no reason in the text).
      item.textContent = tr(item.dataset.name);
      const pdf = !!state.doc && state.doc.type === "PDF";
      if (action === "repairPdf") for (const el of menu.querySelectorAll(".repair-only")) el.hidden = !pdf;
      item.disabled = action === "copyFinding" ? !(state.report && state.report.issues[state.selected])
        : action === "repairPdf" ? !pdf || state.tabs.some(tabDirty)
        : action === "renderAgain" ? !state.doc || !!state.doc.cdar
        : !pdfCache.rendered.size;
      continue;
    }
    else if (action.startsWith("theme:")) reason = null;
    else if (action === "snow") {
      // Falling snow applies to Christmas; in the other appearances it is there but unavailable.
      const on = !!window.faktChristmas?.snowWanted();
      item.textContent = tr(item.dataset.name);
      item.setAttribute("aria-checked", String(on));
      item.classList.toggle("checked", on);
      item.disabled = theme() !== "christmas";
      continue;
    }
    else if (!state.doc) reason = action === "anonymize" ? "Open an invoice first" : NO_INVOICE;
    else reason = reasons[action] ?? null;
    const name = item.dataset.name;
    item.textContent = reason && !["save", "saveAs", "closeInvoice"].includes(action) ? `${tr(name)} — ${tr(reason)}` : tr(name);
    if (item.getAttribute("role") === "menuitemradio") {
      const on = action.startsWith("theme:") ? action.slice(6) === theme()
        : action.startsWith("lang:") ? action.slice(5) === (window.faktI18n?.LANG || "en")
        : action.slice(8) === state.profile;
      item.setAttribute("aria-checked", String(on));
      item.classList.toggle("checked", on);
      if (action.startsWith("theme:") || action.startsWith("lang:")) { item.disabled = false; continue; }
    }
    if (item.dataset.keys) item.insertAdjacentHTML("beforeend", `<span class="keys" data-no-i18n>${esc(keysText(item.dataset.keys))}</span>`);
    item.disabled = !!reason;
  }
}

function closeMenus() {
  for (const m of document.querySelectorAll(".menu")) m.hidden = true;
  for (const b of document.querySelectorAll("[aria-haspopup=menu]")) b.setAttribute("aria-expanded", "false");
}

async function toggleMenu(button, menu) {
  const open = menu.hidden;
  closeMenus();
  if (!open) return;
  await refreshReasons();
  describeItems(menu);
  menu.hidden = false;
  // The Document card's toolbar and drawer clip what overflows them, so their menus are placed on the
  // window, under the button (over it for the drawer's), right-aligned with it.
  if (menu.closest(".document-toolbar, .drawer-head")) {
    const b = button.getBoundingClientRect();
    const w = menu.offsetWidth, h = menu.offsetHeight;
    const vw = document.documentElement.clientWidth, vh = document.documentElement.clientHeight;
    const up = menu.classList.contains("menu-up");
    Object.assign(menu.style, {
      position: "fixed", right: "auto", bottom: "auto",
      left: `${Math.max(0, Math.min(b.right - w, vw - w))}px`,
      top: `${Math.max(0, Math.min(up ? b.top - 2 - h : b.bottom + 2, vh - h))}px`,
    });
  }
  button.setAttribute("aria-expanded", "true");
  const first = menu.querySelector("button:not([disabled])");
  if (first) first.focus({ preventScroll: true });
}

// A shortcut as the Java app writes it in this language (Messages.shortcut): Strg+ in German, Maj+ and Entrée in French.
function keysText(keys) {
  const lang = window.faktI18n?.LANG || "en";
  const shift = { de: "Umschalt+", fr: "Maj+", es: "Mayús+" }[lang] || "Shift+";
  const enter = { de: "Eingabe", fr: "Entrée", es: "Intro" }[lang] || "Enter";
  return keys.replace(/Ctrl\+/g, lang === "de" ? "Strg+" : "Ctrl+").replace(/Shift\+/g, shift)
    .replace(/\bEnter\b/g, enter).replace(/\bEsc\b/g, lang === "fr" ? "Échap" : "Esc");
}

// Language: the window restarts in the chosen language and opens the invoice again (FacturxDesktopApp.chooseLanguage).
let languageChoice = null;
function chooseLanguage(id) {
  const i18n = window.faktI18n;
  if (!i18n || id === i18n.LANG) return;
  languageChoice = id;
  $("languageQuestion").textContent = tr(`Switch to ${i18n.NAMES[id]}?`);
  $("languageCard").hidden = false;
  $("languageRestart").focus();
}
$("languageCancel").addEventListener("click", () => { $("languageCard").hidden = true; languageChoice = null; });
$("languageRestart").addEventListener("click", async () => {
  const id = languageChoice;
  $("languageCard").hidden = true;
  if (!id || !(await confirmDiscard())) return;
  localStorage.setItem(window.faktI18n.KEY, id);
  sessionStorage.setItem("fakt.reopen", state.doc && state.doc.source ? state.doc.source : "");
  state.tabs = [];
  location.reload();
});
$("languageCard").addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); $("languageCancel").click(); } });

function runAction(action) {
  closeMenus();
  if (action.startsWith("theme:")) return setTheme(action.slice(6));
  if (action === "snow") return window.faktChristmas?.setSnow(!window.faktChristmas.snowWanted());
  if (action.startsWith("lang:")) return chooseLanguage(action.slice(5));
  if (action.startsWith("profile:")) {
    state.profile = action.slice(8);
    $("profileSelect").value = state.profile;
    window.faktShell?.refreshValidateLabel();
    return state.doc ? validateNow() : undefined;
  }
  switch (action) {
    case "ublToCii": return convertSyntax("CII");
    case "ciiToUbl": return convertSyntax("UBL");
    case "toFacturx": return convertToPdf(false);
    case "toXRechnung": return convertToPdf(true);
    case "anonymize": return saveAnonymizedCopy();
    case "copyXml": return copyXml();
    case "peppol": return window.faktPeppol?.open();
    case "testInvoice": return window.faktTestInvoice?.open();
    case "codeLists": return window.faktCodeLists?.open();
    case "about": return window.faktAbout?.open();
    case "updates": return window.faktAbout?.checkForUpdates();
    case "palette": return window.faktPalette?.toggle();
    case "open": return pickAndOpen();
    case "save": return save();
    case "saveAs": return saveXmlAs();
    case "closeInvoice": return closeInvoice();
    case "copyFinding": return copyFindingAt(state.selected);
    case "repairPdf": return repairPdfContainer();
    case "renderAgain": { pdfCache.rendered.clear(); return activeTab() ? visualize(activeTab()) : undefined; }
    case "saveVisualization": return saveVisualizationAs();
    case "exit": return tauri.window.getCurrentWindow().close();
  }
}

// The name of the shown XML's file: the invoice's, or the output's file or suggested file.
function selectedSourceName() {
  const tab = activeTab();
  return baseName(tab.kind === "output" ? tab.path || tab.suggestedPath : state.doc.source);
}

// StartScreen: the last two folders, after an ellipsis ("…/XML-Rechnung/FX").
function shortFolder(path) {
  const parts = folderOf(path).split(/[\\/]/).filter(Boolean);
  return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : folderOf(path);
}

function folderOf(path) {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i > 0 ? path.slice(0, i) : path;
}

function joinPath(folder, name) {
  return `${folder}${folder.includes("\\") ? "\\" : "/"}${name}`;
}

function openFiles() {
  return state.tabs.map((t) => t.path).filter(Boolean);
}

async function convertSyntax(to) {
  if (!state.doc) return;
  const from = to === "CII" ? "UBL" : "CII";
  busy(true);
  status(`Converting ${from} to ${to}...`);
  try {
    const result = await invoke("convert_syntax", { xml: xmlText(), source: state.doc.source, to });
    await addOutputTab(result);
    status(result.announce);
    if (result.lost.length) {
      await dialog.message(`${result.lostTitle}\n\n${result.lostText}`, { title: `Convert ${from} to ${to}`, kind: "warning" });
    }
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: `${from} to ${to} failed`, kind: "error" });
  } finally {
    busy(false);
  }
}

async function convertToPdf(xrechnung) {
  if (!state.doc) return;
  const title = xrechnung ? "Convert to ZUGFeRD XRECHNUNG PDF" : "Convert to Factur-X / ZUGFeRD PDF";
  const names = await invoke("default_names", { sourceName: selectedSourceName() });
  const path = await dialog.save({
    title,
    defaultPath: joinPath(folderOf(state.doc.source), xrechnung ? names.xrechnung : names.facturx),
    filters: [{ name: xrechnung ? "ZUGFeRD XRECHNUNG PDF" : "Factur-X / ZUGFeRD PDF", extensions: ["pdf"] }],
  });
  if (!path) return;
  busy(true);
  status(xrechnung ? "Converting to a ZUGFeRD XRECHNUNG PDF..." : "Converting to a Factur-X / ZUGFeRD PDF...");
  try {
    const copy = await invoke("convert_to_pdf", { xml: xmlText(), target: path, xrechnung, openFiles: openFiles() });
    status(`Saved the PDF as ${copy.name}.`);
    rememberRecent(copy.path);
    busy(false);
    const open = await dialog.ask(`Saved ${copy.name}\n\n${copy.text}`, {
      title: copy.title,
      kind: copy.lost.length ? "warning" : "info",
      okLabel: "Open the PDF",
      cancelLabel: "Close",
    });
    if (open && (await confirmDiscard())) await openPath(copy.path);
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: `${title} failed`, kind: "error" });
  } finally {
    busy(false);
  }
}

async function saveAnonymizedCopy() {
  if (!state.doc) return;
  await refreshReasons();
  const syntax = reasons.syntax;
  if (!syntax) {
    await dialog.message("An anonymized copy can be made of a CII invoice or a UBL invoice or credit note.", {
      title: "Save anonymized copy", kind: "error",
    });
    return;
  }
  const pdfPossible = syntax === "CII";
  const preferPdf = pdfPossible && !isOutput() && state.doc.type === "PDF";
  const names = await invoke("default_names", { sourceName: selectedSourceName() });
  const pdfFilter = { name: "Factur-X PDF, pages drawn from the anonymized XML", extensions: ["pdf"] };
  const xmlFilter = { name: "XML invoice", extensions: ["xml"] };
  const path = await dialog.save({
    title: "Save anonymized copy",
    defaultPath: joinPath(folderOf(state.doc.source), preferPdf ? names.anonymizedPdf : names.anonymizedXml),
    filters: pdfPossible ? (preferPdf ? [pdfFilter, xmlFilter] : [xmlFilter, pdfFilter]) : [xmlFilter],
  });
  if (!path) return;
  busy(true);
  status("Anonymizing invoice...");
  try {
    const result = await invoke("anonymized_copy", { xml: xmlText(), target: path, pdf: preferPdf, openFiles: openFiles() });
    rememberRecent(result.path);
    status(result.announce);
  } catch (e) {
    status("");
    await dialog.message(String(e), { title: "Save anonymized copy failed", kind: "error" });
  } finally {
    busy(false);
  }
}

async function copyXml() {
  if (!state.doc) return;
  try {
    await navigator.clipboard.writeText(xmlText());
    status("XML copied to the clipboard.");
  } catch (_) {
    copyText(xmlText(), "XML copied to the clipboard.");
  }
}

$("convertBtn").addEventListener("click", () => toggleMenu($("convertBtn"), $("convertMenu")));
$("toolsBtn").addEventListener("click", () => toggleMenu($("toolsBtn"), $("toolsMenu")));
$("fileBtn").addEventListener("click", () => toggleMenu($("fileBtn"), $("fileMenu")));
$("validateMenuBtn").addEventListener("click", () => toggleMenu($("validateMenuBtn"), $("validateMenu")));
document.querySelector("#convertSplit .split-arrow").addEventListener("click", () => toggleMenu($("convertBtn"), $("convertMenu")));
// While one bar menu is open, moving over a neighbour opens that one (MenuBar).
for (const b of document.querySelectorAll(".bar-menu")) {
  b.addEventListener("mouseenter", () => {
    const open = document.querySelector(".bar-menu[aria-expanded=true]");
    if (open && open !== b) b.click();
  });
}
$("aboutBtn").addEventListener("click", () => toggleMenu($("aboutBtn"), $("aboutMenu")));
$("themeBtn").addEventListener("click", () => toggleMenu($("themeBtn"), $("themeMenu")));
$("langBtn").addEventListener("click", () => toggleMenu($("langBtn"), $("langMenu")));
$("langCode").textContent = (window.faktI18n?.LANG || "en").toUpperCase();
for (const menu of document.querySelectorAll(".menu")) {
  menu.addEventListener("click", (e) => {
    const item = e.target.closest("[data-action]");
    if (item && !item.disabled) runAction(item.dataset.action);
  });
  menu.addEventListener("keydown", (e) => {
    const items = [...menu.querySelectorAll("button:not([disabled])")];
    const i = items.indexOf(document.activeElement);
    if (e.key === "ArrowDown") { e.preventDefault(); items[(i + 1) % items.length]?.focus(); }
    else if (e.key === "ArrowUp") { e.preventDefault(); items[(i - 1 + items.length) % items.length]?.focus(); }
  });
}
document.addEventListener("click", (e) => {
  if (!e.target.closest(".menu-wrap")) closeMenus();
});
$("views").addEventListener("click", (e) => {
  const b = e.target.closest("[data-mode]");
  if (b) setMode(b.dataset.mode);
});
$("docTabs").addEventListener("click", (e) => {
  const close = e.target.closest("[data-close]");
  if (close) {
    e.stopPropagation();
    closeTab(Number(close.dataset.close));
    return;
  }
  const tab = e.target.closest("[data-tab]");
  if (tab) selectTab(Number(tab.dataset.tab));
});

// ---------------------------------------------------------------------------------------------
// Theme and interface zoom, kept between runs (the Java app keeps them in its preferences).

const THEME_KEY = "fakt.theme";
const ZOOM_KEY = "fakt.zoom";
const ZOOM_MIN = 0.8;
const ZOOM_MAX = 1.6;
let appZoom = 1;

function theme() {
  return localStorage.getItem(THEME_KEY) || "light";
}

function setTheme(name) {
  localStorage.setItem(THEME_KEY, name);
  applyTheme();
}

function applyTheme() {
  const t = theme();
  document.documentElement.setAttribute("data-theme", t);
  $("themeBtn").title = `Theme: ${t[0].toUpperCase()}${t.slice(1)}`;
}

function setAppZoom(requested, announce) {
  appZoom = Math.round(Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, requested)) * 10) / 10;
  document.documentElement.style.zoom = String(appZoom);
  if (announce) {
    localStorage.setItem(ZOOM_KEY, String(appZoom));
    status(`Interface zoom ${Math.round(appZoom * 100)}%. Ctrl+= / Ctrl+- change it, Ctrl+0 resets.`);
  }
}

applyTheme();
setAppZoom(Number(localStorage.getItem(ZOOM_KEY)) || 1, false);

// File > Close invoice: back to the start screen, after asking about unsaved changes.
async function closeInvoice() {
  if (!state.doc || !(await confirmDiscard())) return;
  clearTimeout(state.validateTimer);
  state.doc = null;
  state.tabs = [];
  state.active = 0;
  state.report = null;
  state.path = "";
  xmlEditor.value = "";
  $("workspace").hidden = true;
  $("start").hidden = false;
  $("docTitle").hidden = true;
  ["validateBtn", "validateMenuBtn", "saveXmlBtn", "convertBtn", "saveBtn"].forEach((id) => ($(id).disabled = true));
  $("statusPath").textContent = "";
  document.title = "Fakt-utils";
  window.faktViewer.clear("");
  window.faktPeppol?.refreshInvoice(null, null);
  status("Closed the invoice.");
}

// ---------------------------------------------------------------------------------------------
// Pages in place of the work area (New test invoice, Peppol code lists, About); Esc closes them.

let openPage = null;

function showPage(id, message) {
  if (openPage === id) return;
  if (openPage) $(openPage).hidden = true;
  openPage = id;
  $("start").classList.add("under-page");
  $("workspace").classList.add("under-page");
  $(id).hidden = false;
  status(message || "");
}

function closePage() {
  if (!openPage) return;
  $(openPage).hidden = true;
  openPage = null;
  $("start").classList.remove("under-page");
  $("workspace").classList.remove("under-page");
  status("");
}

document.addEventListener("click", (e) => {
  if (e.target.closest("[data-close-page]")) closePage();
  const run = e.target.closest("[data-run]");
  if (run) runAction(run.dataset.run);
});

// Replace this match and go to the next; Replace all is one edit, so one Ctrl+Z undoes it.
function replaceOne() {
  const q = $("findInput").value;
  if (!q || !find.matches.length) return;
  const ta = xmlEditor;
  if (find.index < 0 || ta.value.slice(ta.selectionStart, ta.selectionEnd).toLowerCase() !== q.toLowerCase()) {
    stepFind(1);
    return;
  }
  ta.insertText($("replaceInput").value);
  const keep = find.index;
  runFind();
  find.index = keep - 1;
  stepFind(1);
}

function replaceAll() {
  const q = $("findInput").value;
  if (!q || !find.matches.length) return;
  const ta = xmlEditor;
  const lower = ta.value.toLowerCase();
  const needle = q.toLowerCase();
  let out = "";
  let from = 0;
  let count = 0;
  for (let i = lower.indexOf(needle); i >= 0; i = lower.indexOf(needle, i + needle.length)) {
    out += ta.value.slice(from, i) + $("replaceInput").value;
    from = i + needle.length;
    count++;
  }
  out += ta.value.slice(from);
  // One edit, so a single Ctrl+Z undoes them all.
  ta.replaceAll(out);
  runFind();
  status(`Replaced ${count} match${count === 1 ? "" : "es"}.`);
}

// ---------------------------------------------------------------------------------------------
// Recent files: the last three invoices opened or saved, as the Java start screen shows them.

const RECENT_KEY = "fakt.recent";
const RECENT_LIMIT = 3;

function recentPaths() {
  try {
    return JSON.parse(localStorage.getItem(RECENT_KEY) || "[]").filter((p) => typeof p === "string");
  } catch (_) {
    return [];
  }
}

function rememberRecent(path) {
  const list = recentPaths().filter((p) => !samePath(p, path));
  list.unshift(path);
  localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, RECENT_LIMIT)));
  renderRecent();
}

function renderRecent() {
  const list = recentPaths();
  $("recentClear").hidden = list.length === 0;
  $("recentFiles").innerHTML = list.length
    ? list.map((p, i) => {
        const name = baseName(p);
        return `<div class="start-file"><button class="start-row start-secondary" data-recent="${i}" title="${esc(p)}"><span class="start-file-line" data-no-i18n><span class="start-row-title">${esc(name)}</span><span class="start-row-description">${esc(shortFolder(p))}</span></span></button>
          <button class="quiet-button icon start-remove" data-forget="${i}" title="Remove ${esc(name)}" aria-label="Remove ${esc(name)}">${icon("CLOSE_ICON", 14)}</button></div>`;
      }).join("")
    : `<div class="start-no-files">Invoices you open or save appear here.</div>`;
}

$("recentFiles").addEventListener("click", async (e) => {
  const list = recentPaths();
  const forget = e.target.closest("[data-forget]");
  if (forget) {
    list.splice(Number(forget.dataset.forget), 1);
    localStorage.setItem(RECENT_KEY, JSON.stringify(list));
    renderRecent();
    return;
  }
  const open = e.target.closest("[data-recent]");
  if (open && (await confirmDiscard())) openPath(list[Number(open.dataset.recent)]);
});
$("recentClear").addEventListener("click", () => {
  localStorage.removeItem(RECENT_KEY);
  renderRecent();
});
renderRecent();

$("replaceOne").addEventListener("click", replaceOne);
$("replaceAll").addEventListener("click", replaceAll);
$("replaceInput").addEventListener("keydown", (e) => {
  if (e.key === "Enter") { e.preventDefault(); replaceOne(); }
  else if (e.key === "Escape") { $("findBar").hidden = true; xmlEditor.focus(); }
});

// ---------------------------------------------------------------------------------------------
// Wiring

$("startOpen").addEventListener("click", pickAndOpen);
$("validateBtn").addEventListener("click", validateNow);
$("findBtn").addEventListener("click", () => openFind());
$("foldAllBtn").addEventListener("click", () => xmlEditor.foldAll());
$("unfoldAllBtn").addEventListener("click", () => xmlEditor.unfoldAll());
$("formatBtn").addEventListener("click", async () => {
  try {
    // The same indentation as the Java app's Format command, as one step of undo.
    const formatted = await invoke("pretty_print", { xml: xmlEditor.value });
    xmlEditor.replaceAll(formatted);
    xmlEditor.focus();
  } catch (e) {
    toast(String(e), true);
  }
});

function onEdit() {
  if (typeof placeFindingCard === "function") requestAnimationFrame(placeFindingCard);
  pdfCache.stale = true;
  updateDirty();
  updateGutter();
  scheduleValidation();
}

xmlEditor = window.FaktCM.create($("editorView"), { onChange: onEdit, onCursor: updateCursor });

$("copyReport").addEventListener("click", () => {
  if (!state.report) return;
  // An out-of-date report says so when it is copied.
  const text = state.stale ? `Out of date: the XML changed since validation.\n${state.report.copyText}` : state.report.copyText;
  copyText(text, state.stale ? "Copied the previous validation report (out of date)." : "Copied the validation report to the clipboard.");
});

async function copyText(text, message) {
  try {
    await navigator.clipboard.writeText(text);
  } catch (_) {
    const t = document.createElement("textarea");
    t.value = text;
    document.body.appendChild(t);
    t.select();
    document.execCommand("copy");
    t.remove();
  }
  if (message != null) status(message);
}

$("findings").addEventListener("click", (e) => {
  const copy = e.target.closest("[data-copy-finding]");
  if (copy) {
    const issue = state.report.issues[Number(copy.dataset.copyFinding)];
    const text = state.stale ? `Out of date: the XML changed since validation.\n${issue.copyText}` : issue.copyText;
    copyText(text, `Copied the ${issue.code} finding to the clipboard.`);
    return;
  }
  const li = e.target.closest(".finding");
  if (li) selectFinding(Number(li.dataset.index));
});
$("findings").addEventListener("keydown", (e) => {
  const li = e.target.closest(".finding");
  if (li && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "c") {
    e.preventDefault();
    copyFindingAt(Number(li.dataset.index));
    return;
  }
  if (li && (e.key === "Enter" || e.key === " ")) {
    e.preventDefault();
    selectFinding(Number(li.dataset.index));
  }
});
$("filters").addEventListener("click", (e) => {
  const chip = e.target.closest(".chip");
  if (!chip) return;
  state.filter = chip.dataset.filter;
  document.querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c === chip));
  renderReport();
});

$("setFilter").addEventListener("change", () => {
  state.setFilter = $("setFilter").value;
  renderReport();
});
$("profileSelect").addEventListener("change", () => {
  state.profile = $("profileSelect").value;
  validateNow();
});
$("versionSelect").addEventListener("change", () => {
  const rs = state.report && state.report.ruleSet;
  const version = $("versionSelect").value;
  if (!rs || version === rs.version) return;
  // ValidationScreen.requestedVersion: the default version is asked for as no version.
  state.ruleVersion = version === rs.defaultVersion ? "" : version;
  validateNow();
});

$("findInput").addEventListener("input", runFind);
$("findInput").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    stepFind(e.shiftKey ? -1 : 1);
  } else if (e.key === "Escape") {
    $("findBar").hidden = true;
    xmlEditor.focus();
  }
});
$("findNext").addEventListener("click", () => stepFind(1));
$("findPrev").addEventListener("click", () => stepFind(-1));
$("findClose").addEventListener("click", () => ($("findBar").hidden = true));

document.addEventListener("keydown", (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key.toLowerCase() === "o") { e.preventDefault(); pickAndOpen(); }
  else if (mod && e.shiftKey && e.key.toLowerCase() === "s") { e.preventDefault(); saveXmlAs(); }
  else if (mod && e.shiftKey && e.key.toLowerCase() === "p") { e.preventDefault(); window.faktPalette?.toggle(); }
  else if (mod && !e.shiftKey && e.key.toLowerCase() === "p") { e.preventDefault(); printDocument(); }
  else if (mod && (e.key === "=" || e.key === "+")) { e.preventDefault(); setAppZoom(appZoom + 0.1, true); }
  else if (mod && e.key === "-") { e.preventDefault(); setAppZoom(appZoom - 0.1, true); }
  else if (mod && e.key === "0") { e.preventDefault(); setAppZoom(1, true); }
  else if (mod && e.key.toLowerCase() === "w" && isOutput()) { e.preventDefault(); closeTab(state.active); }
  else if (mod && e.key.toLowerCase() === "s") { e.preventDefault(); save(); }
  else if (mod && e.key.toLowerCase() === "f") { e.preventDefault(); openFind(); }
  else if (mod && e.key.toLowerCase() === "h") { e.preventDefault(); openFind(true); }
  else if (mod && e.key.toLowerCase() === "n") { e.preventDefault(); window.faktTestInvoice?.open(); }
  else if (e.key === "Escape" && openPage && !document.querySelector(".menu:not([hidden])")) { e.preventDefault(); closePage(); }
  else if (e.key === "F5" || (mod && e.key === "Enter")) { e.preventDefault(); validateNow(); }
  // F8 and Shift+F8: the next and the previous finding, wrapping at the ends (ValidationScreen.activateRelative).
  else if (e.key === "F8" && !mod && !e.altKey) { if (stepFinding(e.shiftKey ? -1 : 1)) e.preventDefault(); }

  else if (e.ctrlKey && e.key === "Tab" && state.tabs.length > 1) {
    e.preventDefault();
    selectTab((state.active + (e.shiftKey ? state.tabs.length - 1 : 1)) % state.tabs.length);
  } else if (e.key === "Escape" && document.querySelector(".menu:not([hidden])")) { closeMenus(); }
});

// ---------------------------------------------------------------------------------------------
// The finding card over the XML (FindingCard.forXml in FindingCardOverlay): it hangs under the finding's
// line, drawn over the lines below without becoming part of the text, with a light band on the line and a
// row of dots under the element. The header has the rule, Previous, "2 / 7", Next and Close; then the
// message, the element, the expected values and the technical details with Copy.

var findingCard = { index: -1, techOpen: false, nodes: null }; // var: hideFindingCard can run before this line

const ENGINE_LABELS = { INPUT: "Input checks", DDD: "Profile detection (DDD)", PHIVE: "Invoice rules (phive)", KALTBLUT: "Factur-X container (Kaltblut)", MUSTANG: "Factur-X (Mustang)", XML: "XML structure", SAVE: "Save operation" };
const engineLabel = (issue) => (ENGINE_LABELS[issue.layer] ? tr(ENGINE_LABELS[issue.layer]) : issue.validationLib || "");
const roleText = (role) => {
  const text = String(role || "").replace(/\bfatal(?:[_ -]?error)?\b/gi, "ERROR").trim();
  const upper = text.toUpperCase();
  return upper === "ERROR" ? tr("Error") : upper === "WARNING" || upper === "WARN" ? tr("Warning") : upper === "INFO" || upper === "INFORMATION" ? tr("Information") : text;
};

function hideFindingCard() {
  findingCard.index = -1;
  if (findingCard.nodes) for (const n of findingCard.nodes) n.remove();
  findingCard.nodes = null;
  if (xmlEditor) xmlEditor.view.contentDOM.style.paddingBottom = "";
}

function findingCardHtml(issue, index) {
  const rows = [...document.querySelectorAll("#findings .finding")];
  const position = rows.findIndex((r) => Number(r.dataset.index) === index) + 1;
  const severity = issue.blocking ? "Error" : issue.severity === "WARNING" ? "Warning" : "Information";
  let subtitle = `${tr(severity)} · ${tr(issue.set)}`;
  if (state.stale) subtitle = tr(`${subtitle} · out of date, the element may have moved`);
  const target = findingTarget(issue);
  const named = termOfText(issue.code, issue.message);
  const term = (named && termName(named)) || (target ? target.term : "");
  const crumbs = target ? [...target.crumbs, ...(target.attribute ? [`@${target.attribute}`] : [])] : [];
  const element = !term && !crumbs.length
    ? `<span class="finding-label">${esc(tr("No element reported"))}</span>`
    : `${term ? `<span class="finding-term" data-no-i18n>${esc(term)}</span>` : ""}${crumbs.length ? `<span class="finding-crumb" data-no-i18n title="${esc(issue.location)}">${esc(crumbs.join(" › "))}</span>` : ""}`;
  const tech = [
    ["Validator test", String(issue.test || "").trim().toLowerCase() === "false" ? "" : issue.test, true],
    ["Layer / engine", engineLabel(issue), false],
    ["Rule artefact", issue.artefact, true],
    ["Context", issue.location, true],
    ["Source document", issue.sourceLocation, true],
    ["Validator flag / role", roleText(issue.role), false],
  ].filter(([, v]) => v && String(v).trim());
  const summary = [issue.artefact, engineLabel(issue), roleText(issue.role)].filter((p) => p && String(p).trim()).join(" · ");
  const open = findingCard.techOpen;
  return `<div class="finding-header">${icon(issue.blocking ? "ERROR_ICON" : issue.severity === "WARNING" ? "WARNING_ICON" : "INFO_ICON", 16, issue.blocking ? "sev-error" : issue.severity === "WARNING" ? "sev-warning" : "sev-info")}
      <span class="finding-code" data-no-i18n>${esc(issue.code)}</span><span class="finding-set" data-no-i18n>${esc(subtitle)}</span><span class="spacer"></span>
      <button type="button" class="quiet-button icon finding-nav" data-fc="prev" title="${esc(tr("Previous finding (Shift+F8)"))}" aria-label="${esc(tr("Previous finding"))}">${icon("UP_ICON", 14)}</button>
      <span class="finding-position" data-no-i18n>${position} / ${rows.length}</span>
      <button type="button" class="quiet-button icon finding-nav" data-fc="next" title="${esc(tr("Next finding (F8)"))}" aria-label="${esc(tr("Next finding"))}">${icon("DOWN_ICON", 14)}</button>
      <button type="button" class="quiet-button icon finding-nav" data-fc="close" title="${esc(tr("Close (Esc)"))}" aria-label="${esc(tr("Close finding"))}">${icon("CLOSE_ICON", 14)}</button></div>
    <div class="finding-message" data-no-i18n>${esc(cleanMessage(issue))}</div>
    <div class="finding-line-info"><span class="finding-label">${esc(tr("Element"))}</span>${element}</div>
    ${issue.guidance && issue.guidance.trim() ? `<div class="finding-line-info"><span class="finding-label">${esc(tr("Expected / allowed values"))}</span><span class="finding-guidance" data-no-i18n>${esc(issue.guidance.trim())}</span></div>` : ""}
    <div class="finding-tech">
      <div class="finding-tech-line"><button type="button" class="finding-tech-toggle" data-fc="tech" aria-expanded="${open}">${icon(open ? "DOWN_ICON" : "NEXT_ICON", 14)}${esc(tr("Technical details"))}</button>
        <span class="finding-tech-summary" data-no-i18n${open ? " hidden" : ""}>${esc(summary)}</span><span class="spacer"></span>
        <button type="button" class="finding-tech-toggle" data-fc="copy" title="${esc(tr("Copy this finding with its technical context (Ctrl+C)"))}">${icon("COPY_ICON", 14)}${esc(tr("Copy"))}</button></div>
      <dl class="finding-tech-grid"${open ? "" : " hidden"}>${tech.map(([k, v, mono]) => `<dt>${esc(tr(k))}</dt><dd class="${mono ? "mono" : ""}" data-no-i18n>${esc(String(v).trim())}</dd>`).join("")}</dl>
    </div>`;
}

function showFindingCard(index) {
  const issue = state.report && state.report.issues[index];
  const line = state.lines[index];
  const tab = activeTab();
  if (!issue || !line || !tab || tab.mode !== "XML" || isOutput()) { hideFindingCard(); return; }
  hideFindingCard();
  findingCard.index = index;
  const scroller = xmlEditor.view.scrollDOM;
  const warning = !issue.blocking;
  const band = document.createElement("div");
  band.className = `finding-line-band${warning ? " finding-line-warning" : ""}`;
  const dots = document.createElement("div");
  dots.className = `finding-line-dots${warning ? " finding-line-warning" : ""}`;
  const card = document.createElement("div");
  card.className = `finding-card finding-card-tinted ${warning ? "finding-card-warning" : "finding-card-error"}`;
  card.setAttribute("role", "group");
  card.setAttribute("aria-label", `${issue.code}: ${cleanMessage(issue)}`);
  card.innerHTML = findingCardHtml(issue, index);
  scroller.append(band, dots, card);
  findingCard.nodes = [band, dots, card];
  placeFindingCard();
  requestAnimationFrame(placeFindingCard);
}

// Places the band, the dots and the card under the finding's line, in the scroller's own coordinates so
// that they scroll with the text.
function placeFindingCard() {
  if (!findingCard.nodes) return;
  const [band, dots, card] = findingCard.nodes;
  const view = xmlEditor.view;
  const scroller = view.scrollDOM;
  const doc = view.state.doc;
  const at = state.lines[findingCard.index];
  if (!at) return hideFindingCard();
  const line = doc.line(Math.max(1, Math.min(at[0], doc.lines)));
  const block = view.lineBlockAt(line.from);
  const box = scroller.getBoundingClientRect();
  const top = view.documentTop - box.top + scroller.scrollTop;
  const left = view.contentDOM.getBoundingClientRect().left - box.left + scroller.scrollLeft;
  Object.assign(band.style, { top: `${top + block.top}px`, height: `${block.height}px`, left: `${left}px`, width: `${Math.max(0, scroller.scrollWidth - left)}px` });
  const first = line.from + Math.max(0, line.text.search(/\S/));
  const start = view.coordsAtPos(Math.min(Math.max(first, line.from + (at[1] || 1) - 1), line.to));
  const end = view.coordsAtPos(line.to);
  if (start && end && end.right > start.left) {
    Object.assign(dots.style, { display: "", top: `${top + block.bottom - 3}px`, left: `${start.left - box.left + scroller.scrollLeft}px`, width: `${end.right - start.left}px` });
  } else dots.style.display = "none";
  const cardLeft = Math.min(left + 24, 56 + left);
  card.style.left = `${cardLeft}px`;
  card.style.width = `${Math.max(240, Math.min(700, scroller.clientWidth - cardLeft - 18))}px`;
  card.style.top = `${top + block.bottom + 8}px`;
  // The editor scrolls no further than its text: under the last lines, make room for the card.
  const needed = top + block.bottom + 8 + card.offsetHeight + 8 - (top + view.contentHeight);
  view.contentDOM.style.paddingBottom = needed > 0 ? `${needed}px` : "";
}

if (xmlEditor) {
  new ResizeObserver(() => placeFindingCard()).observe(xmlEditor.view.scrollDOM);
}

document.addEventListener("click", (e) => {
  const button = e.target.closest && e.target.closest(".finding-card [data-fc]");
  if (!button) return;
  const action = button.dataset.fc;
  if (action === "prev" || action === "next") stepFinding(action === "prev" ? -1 : 1);
  else if (action === "close") closeFindingCardToRow();
  else if (action === "copy") copyFindingAt(findingCard.index);
  else if (action === "tech") {
    findingCard.techOpen = !findingCard.techOpen;
    const index = findingCard.index;
    const card = findingCard.nodes && findingCard.nodes[2];
    if (card) { card.innerHTML = findingCardHtml(state.report.issues[index], index); placeFindingCard(); card.querySelector('[data-fc="tech"]').focus(); }
  }
});

// Esc or the card's close button: the card goes, and the focus goes back to the finding's row.
function closeFindingCardToRow() {
  const index = findingCard.index;
  hideFindingCard();
  const row = document.querySelector(`#findings .finding[data-index="${index}"]`);
  if (row) row.focus({ preventScroll: true });
}
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && findingCard.nodes && !document.querySelector(".menu:not([hidden])")
      && (e.target.closest?.(".finding-card, #findings, .cm-editor"))) {
    e.preventDefault();
    e.stopPropagation();
    closeFindingCardToRow();
  }
}, true);

// The WebView's own reload (Ctrl+R, Ctrl+Shift+R, Ctrl+F5, Shift+F5, the Refresh key) would start the app
// again and drop unsaved XML without asking; the Java app has no such key. F5 itself validates (below).
document.addEventListener("keydown", (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if ((mod && !e.altKey && e.key.toLowerCase() === "r") || e.key === "BrowserRefresh"
      || (e.key === "F5" && (mod || e.shiftKey)) || e.key === "BrowserBack" || e.key === "BrowserForward") {
    e.preventDefault();
  }
}, true);

// Right-click: the app's own menus, as in the Java app, never the WebView's (Back, Refresh, Print,
// Inspect): its Refresh started the app again and dropped unsaved XML. The XML editor has Copy, Paste and
// a Peppol lookup of the selection (XmlEditorMenu), a finding has Copy finding and Copy report
// (ValidationScreen.RowCell); a text field keeps its own edit menu, and selected text elsewhere gets Copy.
const contextMenu = document.createElement("div");
contextMenu.className = "menu context-menu";
contextMenu.setAttribute("role", "menu");
contextMenu.hidden = true;
document.body.appendChild(contextMenu);
contextMenu.addEventListener("keydown", (e) => {
  const items = [...contextMenu.querySelectorAll("button:not([disabled])")];
  const i = items.indexOf(document.activeElement);
  if (e.key === "ArrowDown") { e.preventDefault(); items[(i + 1) % items.length]?.focus(); }
  else if (e.key === "ArrowUp") { e.preventDefault(); items[(i - 1 + items.length) % items.length]?.focus(); }
  else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMenus(); }
});
window.addEventListener("blur", () => { if (!contextMenu.hidden) closeMenus(); });

// Shows `items` ({ label, keys?, disabled?, run } or "-") at the pointer; `avoid` is the selection's box,
// which the menu does not cover when it can sit under or over it (XmlEditorMenu.menuPosition).
function showContextMenu(x, y, items, avoid = null) {
  closeMenus();
  contextMenu.textContent = "";
  for (const item of items) {
    if (item === "-") { contextMenu.appendChild(document.createElement("hr")); continue; }
    const b = document.createElement("button");
    b.setAttribute("role", "menuitem");
    b.textContent = tr(item.label);
    if (item.keys) b.insertAdjacentHTML("beforeend", `<span class="keys" data-no-i18n>${esc(keysText(item.keys))}</span>`);
    b.disabled = !!item.disabled;
    b.addEventListener("click", () => { closeMenus(); item.run(); });
    contextMenu.appendChild(b);
  }
  contextMenu.hidden = false;
  const w = contextMenu.offsetWidth, h = contextMenu.offsetHeight;
  const vw = document.documentElement.clientWidth, vh = document.documentElement.clientHeight;
  const left = Math.max(0, Math.min(x, vw - w));
  let top = y + h <= vh ? y : y - h;
  top = Math.max(0, Math.min(top, vh - h));
  if (avoid && left < avoid.right && left + w > avoid.left && top < avoid.bottom && top + h > avoid.top) {
    if (avoid.bottom + 4 + h <= vh) top = avoid.bottom + 4;
    else if (avoid.top - 4 - h >= 0) top = avoid.top - 4 - h;
  }
  contextMenu.style.left = `${left}px`;
  contextMenu.style.top = `${top}px`;
  contextMenu.querySelector("button:not([disabled])")?.focus({ preventScroll: true });
}

// What the editor's Peppol lookup sends for the selection (XmlEditorMenu.lookupText): a participant ID as
// it is; with a four-digit schemeID on the line, scheme:selection; otherwise Directory search text of at
// most 200 characters. null when nothing usable is selected.
function editorLookupText() {
  const view = xmlEditor.view;
  const sel = view.state.selection.main;
  if (sel.empty) return null;
  const selected = view.state.sliceDoc(sel.from, sel.to);
  if (/[\r\n]/.test(selected)) return null;
  const text = selected.trim().replace(/\s+/g, " ");
  if (!text) return null;
  if (window.faktPeppol?.looksLikeParticipantId(text)) return text;
  const line = view.state.doc.lineAt(sel.from);
  const from = sel.from - line.from, to = from + selected.length;
  let before = null, after = null;
  for (const m of line.text.matchAll(/schemeID\s*=\s*(["'])([^"']*)\1/g)) {
    const end = m.index + m[0].length;
    if (end <= from) before = m[2].trim();
    else if (m.index >= to && after === null) after = m[2].trim();
  }
  const scheme = before ?? after;
  if (scheme && /^\d{4}$/.test(scheme) && !text.includes(" ")) return `${scheme}:${text}`;
  return text.length > 200 ? null : text;
}

function editorLookupLabel(target, selected) {
  if (target === null) return selected ? "Peppol lookup (select one line, up to 200 characters)" : "Peppol lookup";
  const shown = target.length > 40 ? `${target.slice(0, 39).trim()}…` : target;
  return window.faktPeppol?.looksLikeParticipantId(target) ? `Peppol lookup ${shown}` : `Search Peppol Directory for “${shown}”`;
}

function selectionBox() {
  const view = xmlEditor.view;
  const sel = view.state.selection.main;
  if (sel.empty) return null;
  const a = view.coordsAtPos(sel.from), b = view.coordsAtPos(sel.to);
  if (!a || !b) return null;
  return { left: Math.min(a.left, b.left), right: Math.max(a.right, b.right), top: Math.min(a.top, b.top), bottom: Math.max(a.bottom, b.bottom) };
}

function copyFindingAt(index) {
  const issue = state.report?.issues[index];
  if (!issue) return;
  const text = state.stale ? `Out of date: the XML changed since validation.\n${issue.copyText}` : issue.copyText;
  copyText(text, `Copied the ${issue.code} finding to the clipboard.`);
}

document.addEventListener("contextmenu", (e) => {
  const target = e.target instanceof Element ? e.target : e.target.parentElement;
  if (target?.closest("input, textarea, select")) return;
  e.preventDefault();
  if (target?.closest("#editorView") && state.doc) {
    const view = xmlEditor.view;
    // A right-click outside the selection moves the caret there, as in the Java editor.
    const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
    const sel = view.state.selection.main;
    if (pos !== null && (sel.empty || pos < sel.from || pos > sel.to)) view.dispatch({ selection: { anchor: pos } });
    xmlEditor.focus();
    const selected = !view.state.selection.main.empty;
    const lookup = editorLookupText();
    showContextMenu(e.clientX, e.clientY, [
      { label: "Copy", disabled: !selected, run: () => {
        const s = view.state.selection.main;
        copyText(view.state.sliceDoc(s.from, s.to), null);
        xmlEditor.focus();
      } },
      { label: "Paste", run: async () => {
        try {
          const text = await navigator.clipboard.readText();
          if (text) xmlEditor.insertText(text);
        } catch (_) { /* nothing to paste */ }
        xmlEditor.focus();
      } },
      "-",
      { label: editorLookupLabel(lookup, selected), disabled: lookup === null, run: () => window.faktPeppol?.submit(lookup) },
    ], selectionBox());
    return;
  }
  const finding = target?.closest("#findings .finding");
  if (finding) {
    const index = Number(finding.dataset.index);
    state.selected = index;
    for (const el of document.querySelectorAll(".finding")) el.classList.toggle("selected", el === finding);
    finding.focus({ preventScroll: true });
    showContextMenu(e.clientX, e.clientY, [
      { label: "Copy finding (Ctrl+C)", run: () => copyFindingAt(index) },
      { label: state.stale ? "Copy previous report" : "Copy report", disabled: !state.report, run: () => $("copyReport").click() },
    ]);
    return;
  }
  const text = String(window.getSelection() || "");
  if (text.trim()) showContextMenu(e.clientX, e.clientY, [{ label: "Copy", run: () => copyText(text, null) }]);
  else closeMenus();
});

// Drag and drop a file onto the window.
tauri.event.listen("tauri://drag-enter", () => ($("dropHint").hidden = false));
tauri.event.listen("tauri://drag-leave", () => ($("dropHint").hidden = true));
tauri.event.listen("tauri://drag-drop", async (event) => {
  $("dropHint").hidden = true;
  const paths = (event.payload && event.payload.paths) || [];
  if (paths.length && (await confirmDiscard())) await openPath(paths[0]);
});

// Ask before closing over unsaved changes. Tauri's listener closes the window afterwards with destroy(),
// which the window may call only because capabilities/default.json allows core:window:allow-destroy;
// without it every close (the X button, File > Exit, Alt+F4) was refused and the window stayed open.
tauri.window.getCurrentWindow().onCloseRequested(async (event) => {
  if (!(await confirmDiscard())) event.preventDefault();
});

invoke("app_version").then((v) => {
  if (!state.doc && !$("statusMsg").textContent) status("Invoice engine ready.");
});
// After a language change, the invoice that was open opens again.
const reopen = sessionStorage.getItem("fakt.reopen");
sessionStorage.removeItem("fakt.reopen");
if (reopen !== null) { if (reopen) openPath(reopen); }
else invoke("initial_file").then((path) => path && openPath(path));
