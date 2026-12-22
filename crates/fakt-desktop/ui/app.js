// Fakt-utils desktop: the window's behaviour. Every action calls a Rust command (src/main.rs).
"use strict";

const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
const dialog = tauri.dialog;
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

const MODE_KEY = "fakt.documentMode";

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
    showDocument(doc);
    rememberRecent(doc.source);
    status("");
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
  const remembered = localStorage.getItem(MODE_KEY);
  state.tabs = [{
    kind: "invoice",
    title: doc.name,
    path: doc.source,
    xml: doc.xml,
    saved: null,
    mode: doc.type === "PDF" ? (remembered || "PDF") : (remembered === "RENDERED" ? "RENDERED" : "XML"),
  }];
  state.active = 0;
  pdfCache.original = null;
  pdfCache.rendered.clear();
  $("start").hidden = true;
  $("workspace").hidden = false;
  $("docTitle").hidden = false;
  $("docName").textContent = doc.name;
  $("docFormat").textContent = doc.type === "PDF" ? `${doc.format} · ${doc.pages} page${doc.pages === 1 ? "" : "s"}` : doc.format;
  $("statusPath").textContent = doc.source;
  xmlEditor.value = doc.xml;
  // The editor keeps line ends as LF; compare edits with what it holds, not with the file's bytes.
  state.savedXml = xmlEditor.value;
  xmlEditor.scrollTop = 0;
  ["validateBtn", "saveXmlBtn"].forEach((id) => ($(id).disabled = false));
  renderOverview(doc.summary, doc);
  setReport(doc.report, false);
  updateDirty();
  updateGutter();
  document.title = `${doc.name} – Fakt-utils`;
  $("convertBtn").disabled = false;
  renderTabs();
  showMode();
  // open_invoice validates with Auto; the rules chosen for the last invoice stay chosen.
  if (state.profile !== "DEFAULT") validateNow();
}

// ---------------------------------------------------------------------------------------------
// Overview

const TYPE_CODES = { "380": "Commercial invoice", "381": "Credit note", "384": "Corrected invoice", "386": "Prepayment invoice", "389": "Self-billed invoice", "751": "Invoice information" };

function renderOverview(s, doc) {
  state.summary = s;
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
  if (state.summary && state.doc) renderOverview(state.summary, state.doc);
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
    window.faktPeppol.open("directory");
    $("dirQuery").value = search.dataset.dirSearch;
    $("dirForm").requestSubmit();
  }
});

// ---------------------------------------------------------------------------------------------
// Validation

const SEVERITY_ORDER = { FATAL: 0, ERROR: 1, WARNING: 2, INFO: 3, OK: 4 };

async function setReport(report, stale) {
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

function renderVerdict() {
  const r = state.report;
  $("copyReport").disabled = !r;
  const v = $("verdict");
  if (!r) {
    v.textContent = "";
    v.className = "verdict";
    return;
  }
  if (state.stale) {
    v.textContent = "Changed since the last check";
    v.className = "verdict stale";
  } else if (r.blockingCount > 0) {
    const parts = [];
    if (r.fatalCount) parts.push(`${r.fatalCount} fatal`);
    if (r.errorCount) parts.push(`${r.errorCount} error${r.errorCount === 1 ? "" : "s"}`);
    if (r.warningCount) parts.push(`${r.warningCount} warning${r.warningCount === 1 ? "" : "s"}`);
    v.textContent = parts.join(", ");
    v.className = "verdict bad";
  } else if (r.warningCount > 0) {
    v.textContent = `Valid, ${r.warningCount} warning${r.warningCount === 1 ? "" : "s"}`;
    v.className = "verdict warn";
  } else {
    v.textContent = "Valid";
    v.className = "verdict ok";
  }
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
  $("ruleSet").title = rs ? `Default version ${rs.defaultVersion}; registered: ${rs.versions.join(", ")}` : "";
  $("versionGroup").hidden = !pick;
  if (pick) {
    // ValidationScreen: the list names the versions; the label says when the rules are not the default.
    $("versionSelect").innerHTML = rs.options
      .map((o) => `<option value="${esc(o.version)}"${o.version === rs.version ? " selected" : ""}>${esc(o.label)}</option>`)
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
  const items = r.issues
    .map((issue, i) => ({ issue, i }))
    .filter(({ issue }) => matchesFilter(issue));
  if (items.length === 0) {
    list.innerHTML = `<li class="empty">No findings of this kind.</li>`;
    return;
  }
  list.innerHTML = items
    .map(({ issue, i }) => {
      const line = state.lines[i];
      const where = [line ? `line ${line[0]}` : "", issue.location].filter(Boolean).join(" · ");
      const details = [
        issue.validationLib ? `Checked by ${issue.validationLib}` : "",
        issue.artefact ? `Rules: ${issue.artefact}` : "",
        issue.test ? `Test: ${issue.test}` : "",
        issue.role ? `Level: ${issue.role}` : "",
      ].filter(Boolean);
      return `<li class="finding${i === state.selected ? " selected" : ""}" data-index="${i}" tabindex="0">
        <span class="sev ${esc(issue.severity)}">${esc(issue.severity)}</span>
        <span class="code">${esc(issue.code)}</span>
        <span class="msg">${esc(issue.message)}</span>
        ${where ? `<span class="meta">${esc(where)}</span>` : ""}
        ${details.length ? `<span class="details">${details.map(esc).join("<br>")}</span>` : ""}
        <button class="ghost small copy-finding" data-copy-finding="${i}" title="Copy this finding">Copy</button>
      </li>`;
    })
    .join("");
}

function selectFinding(index) {
  if (activeTab() && activeTab().mode !== "XML") setMode("XML");
  state.selected = index;
  for (const el of document.querySelectorAll(".finding")) {
    el.classList.toggle("selected", Number(el.dataset.index) === index);
  }
  const line = state.lines[index];
  if (line) goToLine(line[0], line[1]);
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
    status(isDirty() && state.doc.type === "PDF" ? "Checked the edited XML. The PDF container is checked again when you save." : "");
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

async function save() {
  if (isOutput()) return saveOutput();
  if (!state.doc || !isDirty()) return;
  busy(true);
  status("Saving…");
  try {
    const xml = xmlText();
    const result = await invoke("save_invoice", { path: state.path, xml });
    state.savedXml = xml;
    await setReport(result.report, false);
    updateDirty();
    // A save can change the container (a ZUGFeRD PDF is written as Factur-X): read it again.
    try {
      const doc = await invoke("open_invoice", { path: state.path });
      $("docFormat").textContent = doc.type === "PDF" ? `${doc.format} · ${doc.pages} page${doc.pages === 1 ? "" : "s"}` : doc.format;
      state.doc = Object.assign(state.doc, { format: doc.format, summary: doc.summary });
      renderOverview(doc.summary, doc);
    } catch (_) {
      /* the save itself succeeded */
    }
    pdfCache.original = null;
    if (activeTab() && activeTab().mode === "PDF") showMode();
    toast(`Saved ${state.doc.name}.`);
    status("");
  } catch (e) {
    status("");
    toast(String(e), true);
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
    toast(`Wrote ${wrote}.`);
  } catch (e) {
    toast(String(e), true);
  }
}

function updateDirty() {
  const tab = activeTab();
  const dirty = tab ? tabDirty(tab) : false;
  $("dirtyMark").hidden = !dirty;
  $("saveBtn").disabled = !tab || (!isOutput() && !dirty);
  $("saveBtn").textContent = isOutput() ? "Save…" : "Save";
  $("saveBtn").title = isOutput() ? "Save this result to a file" : "Save into the invoice file (Ctrl+S)";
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
  else if (tab.kind === "invoice") renderOverview(state.doc.summary, state.doc);
  renderReport();
  updateGutter();
  xmlEditor.scrollTop = tab.scroll || 0;
  syncGutter();
  updateDirty();
  renderTabs();
  showMode();
  if (!tab.report) validateNow();
}

function renderTabs() {
  const box = $("docTabs");
  box.hidden = state.tabs.length < 2;
  box.innerHTML = state.tabs
    .map((tab, i) => `<div class="doc-tab${i === state.active ? " active" : ""}" data-tab="${i}" role="tab" aria-selected="${i === state.active}" tabindex="0">
        <span class="tab-name">${esc(tab.title)}</span><span class="tab-dirty" title="Not saved"${tabDirty(tab) ? "" : " hidden"}>●</span>
        ${tab.kind === "output" ? `<button class="tab-close ghost small" title="Close this tab" data-close="${i}">✕</button>` : ""}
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
    toast(`Saved ${baseName(wrote)}.`);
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
  if (tab.kind === "invoice") localStorage.setItem(MODE_KEY, mode);
  showMode();
}

async function showMode() {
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
    if (["peppol", "testInvoice", "codeLists", "about", "updates"].includes(action)) reason = null;
    else if (action.startsWith("theme:")) reason = action.slice(6) === theme() ? "In use" : null;
    else if (!state.doc) reason = action === "anonymize" ? "Open an invoice first" : NO_INVOICE;
    else reason = reasons[action] ?? null;
    const name = item.dataset.name;
    item.textContent = reason ? `${name} — ${reason}` : name;
    if (item.dataset.keys) item.insertAdjacentHTML("beforeend", `<span class="keys">${esc(item.dataset.keys)}</span>`);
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
  button.setAttribute("aria-expanded", "true");
  const first = menu.querySelector("button:not([disabled])");
  if (first) first.focus();
}

function runAction(action) {
  closeMenus();
  if (action.startsWith("theme:")) return setTheme(action.slice(6));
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
  }
}

// The name of the shown XML's file: the invoice's, or the output's file or suggested file.
function selectedSourceName() {
  const tab = activeTab();
  return baseName(tab.kind === "output" ? tab.path || tab.suggestedPath : state.doc.source);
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
    status("");
    toast(result.announce);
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
    status("");
    rememberRecent(result.path);
    toast(result.announce);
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
$("aboutBtn").addEventListener("click", () => toggleMenu($("aboutBtn"), $("aboutMenu")));
$("themeBtn").addEventListener("click", () => toggleMenu($("themeBtn"), $("themeMenu")));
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
  if (t === "light") document.documentElement.removeAttribute("data-theme");
  else document.documentElement.setAttribute("data-theme", t);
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
  ["validateBtn", "saveXmlBtn", "convertBtn", "saveBtn"].forEach((id) => ($(id).disabled = true));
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
        return `<li><button class="ghost recent-open" data-recent="${i}" title="${esc(p)}"><span class="recent-name">${esc(name)}</span><span class="muted recent-folder">${esc(folderOf(p))}</span></button>
          <button class="ghost small" data-forget="${i}" title="Remove ${esc(name)} from recent files" aria-label="Remove ${esc(name)} from recent files">✕</button></li>`;
      }).join("")
    : `<li class="muted">Invoices you open or save appear here.</li>`;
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

$("openBtn").addEventListener("click", pickAndOpen);
$("startOpen").addEventListener("click", pickAndOpen);
$("validateBtn").addEventListener("click", validateNow);
$("saveBtn").addEventListener("click", save);
$("saveXmlBtn").addEventListener("click", saveXmlAs);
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
  status(message);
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
  else if (e.ctrlKey && e.key === "Tab" && state.tabs.length > 1) {
    e.preventDefault();
    selectTab((state.active + (e.shiftKey ? state.tabs.length - 1 : 1)) % state.tabs.length);
  } else if (e.key === "Escape" && document.querySelector(".menu:not([hidden])")) { closeMenus(); }
});

// Drag and drop a file onto the window.
tauri.event.listen("tauri://drag-enter", () => ($("dropHint").hidden = false));
tauri.event.listen("tauri://drag-leave", () => ($("dropHint").hidden = true));
tauri.event.listen("tauri://drag-drop", async (event) => {
  $("dropHint").hidden = true;
  const paths = (event.payload && event.payload.paths) || [];
  if (paths.length && (await confirmDiscard())) await openPath(paths[0]);
});

// Ask before closing over unsaved changes.
tauri.window.getCurrentWindow().onCloseRequested(async (event) => {
  if (!(await confirmDiscard())) event.preventDefault();
});

invoke("app_version").then((v) => {
  if (!state.doc) $("statusPath").textContent = `Fakt-utils ${v}`;
});
invoke("initial_file").then((path) => path && openPath(path));
