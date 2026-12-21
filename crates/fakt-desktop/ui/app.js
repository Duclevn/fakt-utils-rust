// Fakt-utils desktop: the window's behaviour. Every action calls a Rust command (src/main.rs).
"use strict";

const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
const dialog = tauri.dialog;
const $ = (id) => document.getElementById(id);

const LINE_HEIGHT = 20;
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

function xmlText() {
  return $("xml").value;
}

function isDirty() {
  return state.doc !== null && xmlText() !== state.savedXml;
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
  busy(true);
  status("Opening…");
  try {
    const doc = await invoke("open_invoice", { path });
    showDocument(doc);
    status("");
  } catch (e) {
    status("");
    toast(String(e), true);
  } finally {
    busy(false);
  }
}

async function confirmDiscard() {
  if (!isDirty()) return true;
  return await dialog.ask("The XML has changes that are not saved. Discard them?", {
    title: "Unsaved changes",
    kind: "warning",
    okLabel: "Discard",
    cancelLabel: "Keep editing",
  });
}

function showDocument(doc) {
  state.doc = doc;
  state.path = doc.source;
  state.selected = -1;
  $("start").hidden = true;
  $("workspace").hidden = false;
  $("docTitle").hidden = false;
  $("docName").textContent = doc.name;
  $("docFormat").textContent = doc.type === "PDF" ? `${doc.format} · ${doc.pages} page${doc.pages === 1 ? "" : "s"}` : doc.format;
  $("statusPath").textContent = doc.source;
  $("xml").value = doc.xml;
  // The editor keeps line ends as LF; compare edits with what it holds, not with the file's bytes.
  state.savedXml = $("xml").value;
  $("xml").scrollTop = 0;
  ["validateBtn", "saveXmlBtn"].forEach((id) => ($(id).disabled = false));
  renderOverview(doc.summary, doc);
  setReport(doc.report, false);
  updateDirty();
  updateGutter();
  document.title = `${doc.name} – Fakt-utils`;
}

// ---------------------------------------------------------------------------------------------
// Overview

const TYPE_CODES = { "380": "Commercial invoice", "381": "Credit note", "384": "Corrected invoice", "386": "Prepayment invoice", "389": "Self-billed invoice", "751": "Invoice information" };

function renderOverview(s, doc) {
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
    .map(([k, v, cls]) => `<dt>${esc(k)}</dt><dd class="${cls || ""}">${esc(v)}</dd>`)
    .join("");
}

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
  $("ruleSet").textContent = rs ? `${rs.name} (${rs.id})` : "";
  $("ruleSet").title = rs ? `Default version ${rs.defaultVersion}; registered: ${rs.versions.join(", ")}` : "";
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
      </li>`;
    })
    .join("");
}

function selectFinding(index) {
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
    const report = isDirty()
      ? await invoke("validate_text", { path: state.path, xml: xmlText() })
      : await invoke("validate_file", { path: state.path });
    await setReport(report, false);
    status(isDirty() && state.doc.type === "PDF" ? "Checked the edited XML. The PDF container is checked again when you save." : "");
  } catch (e) {
    toast(String(e), true);
    status("");
  } finally {
    busy(false);
  }
}

// After an edit, check the XML again once typing pauses.
function scheduleValidation() {
  state.stale = true;
  renderVerdict();
  clearTimeout(state.validateTimer);
  state.validateTimer = setTimeout(async () => {
    const xml = xmlText();
    try {
      const report = await invoke("validate_text", { path: state.path, xml });
      if (xml === xmlText()) await setReport(report, false);
    } catch (_) {
      /* the next edit or Validate tries again */
    }
  }, 900);
}

// ---------------------------------------------------------------------------------------------
// Saving

async function save() {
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
  const base = state.doc.name.replace(/\.(pdf|xml)$/i, "");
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
  const dirty = isDirty();
  $("dirtyMark").hidden = !dirty;
  $("saveBtn").disabled = !dirty;
}

// ---------------------------------------------------------------------------------------------
// The editor

function updateGutter() {
  const text = xmlText();
  let count = 1;
  for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) === 10) count++;
  const marks = new Map();
  if (state.report && !state.stale) {
    state.report.issues.forEach((issue, i) => {
      const line = state.lines[i];
      if (!line) return;
      const cls = issue.blocking ? "mark-error" : issue.severity === "WARNING" ? "mark-warning" : "";
      if (cls && marks.get(line[0]) !== "mark-error") marks.set(line[0], cls);
    });
  }
  let html = "";
  for (let n = 1; n <= count; n++) {
    const cls = marks.get(n);
    html += cls ? `<span class="${cls}">${n}</span>\n` : `${n}\n`;
  }
  $("gutter").innerHTML = html;
  syncGutter();
}

function syncGutter() {
  $("gutter").scrollTop = $("xml").scrollTop;
}

function lineStart(text, line) {
  let pos = 0;
  for (let n = 1; n < line; n++) {
    const next = text.indexOf("\n", pos);
    if (next < 0) return text.length;
    pos = next + 1;
  }
  return pos;
}

function goToLine(line, column = 1) {
  const ta = $("xml");
  const text = ta.value;
  const start = lineStart(text, line);
  let end = text.indexOf("\n", start);
  if (end < 0) end = text.length;
  ta.focus();
  ta.setSelectionRange(Math.min(start + column - 1, end), end);
  ta.scrollTop = Math.max(0, (line - 1) * LINE_HEIGHT - ta.clientHeight / 3);
  syncGutter();
  updateCursor();
}

function updateCursor() {
  const ta = $("xml");
  const before = ta.value.slice(0, ta.selectionStart);
  const line = before.split("\n").length;
  const col = ta.selectionStart - before.lastIndexOf("\n");
  $("cursorPos").textContent = state.doc ? `Ln ${line}, Col ${col}` : "";
}

// Indents the XML: one element a line, text kept as it is.
function formatXml(text) {
  const doc = new DOMParser().parseFromString(text, "application/xml");
  if (doc.getElementsByTagName("parsererror").length) throw new Error("The XML is not well-formed, so it cannot be formatted.");
  const attrEsc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/"/g, "&quot;");
  const textEsc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const out = [];
  const decl = text.match(/^\uFEFF?\s*(<\?xml[^?]*\?>)/);
  if (decl) out.push(decl[1]);
  const walk = (node, depth) => {
    const pad = "  ".repeat(depth);
    switch (node.nodeType) {
      case Node.ELEMENT_NODE: {
        const attrs = Array.from(node.attributes).map((a) => ` ${a.name}="${attrEsc(a.value)}"`).join("");
        const kids = Array.from(node.childNodes).filter((c) => !(c.nodeType === Node.TEXT_NODE && !c.nodeValue.trim()));
        if (kids.length === 0) out.push(`${pad}<${node.tagName}${attrs}/>`);
        else if (kids.every((c) => c.nodeType === Node.TEXT_NODE || c.nodeType === Node.CDATA_SECTION_NODE)) {
          const inner = kids.map((c) => (c.nodeType === Node.CDATA_SECTION_NODE ? `<![CDATA[${c.nodeValue}]]>` : textEsc(c.nodeValue))).join("");
          out.push(`${pad}<${node.tagName}${attrs}>${inner}</${node.tagName}>`);
        } else {
          out.push(`${pad}<${node.tagName}${attrs}>`);
          kids.forEach((c) => walk(c, depth + 1));
          out.push(`${pad}</${node.tagName}>`);
        }
        break;
      }
      case Node.TEXT_NODE: out.push(pad + textEsc(node.nodeValue.trim())); break;
      case Node.CDATA_SECTION_NODE: out.push(`${pad}<![CDATA[${node.nodeValue}]]>`); break;
      case Node.COMMENT_NODE: out.push(`${pad}<!--${node.nodeValue}-->`); break;
      case Node.PROCESSING_INSTRUCTION_NODE: out.push(`${pad}<?${node.target} ${node.data}?>`); break;
    }
  };
  Array.from(doc.childNodes).forEach((c) => walk(c, 0));
  return out.join("\n") + "\n";
}

// ---------------------------------------------------------------------------------------------
// Find

const find = { matches: [], index: -1 };

function openFind() {
  if (!state.doc) return;
  $("findBar").hidden = false;
  const ta = $("xml");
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
  const ta = $("xml");
  const line = ta.value.slice(0, at).split("\n").length;
  ta.focus();
  ta.setSelectionRange(at, at + $("findInput").value.length);
  ta.scrollTop = Math.max(0, (line - 1) * LINE_HEIGHT - ta.clientHeight / 3);
  syncGutter();
  $("findCount").textContent = `${find.index + 1} of ${find.matches.length}`;
}

// ---------------------------------------------------------------------------------------------
// Wiring

$("openBtn").addEventListener("click", pickAndOpen);
$("startOpen").addEventListener("click", pickAndOpen);
$("validateBtn").addEventListener("click", validateNow);
$("saveBtn").addEventListener("click", save);
$("saveXmlBtn").addEventListener("click", saveXmlAs);
$("findBtn").addEventListener("click", openFind);
$("formatBtn").addEventListener("click", () => {
  try {
    const ta = $("xml");
    ta.focus();
    ta.select();
    // execCommand keeps the change on the editor's undo stack.
    if (!document.execCommand("insertText", false, formatXml(ta.value))) ta.value = formatXml(ta.value);
    onEdit();
  } catch (e) {
    toast(e.message, true);
  }
});

function onEdit() {
  updateDirty();
  updateGutter();
  scheduleValidation();
}

const ta = $("xml");
ta.addEventListener("input", onEdit);
ta.addEventListener("scroll", syncGutter);
ta.addEventListener("keyup", updateCursor);
ta.addEventListener("click", updateCursor);
ta.addEventListener("keydown", (e) => {
  if (e.key === "Tab" && !e.ctrlKey && !e.metaKey) {
    e.preventDefault();
    document.execCommand("insertText", false, "  ");
  }
});

$("findings").addEventListener("click", (e) => {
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

$("findInput").addEventListener("input", runFind);
$("findInput").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    stepFind(e.shiftKey ? -1 : 1);
  } else if (e.key === "Escape") {
    $("findBar").hidden = true;
    $("xml").focus();
  }
});
$("findNext").addEventListener("click", () => stepFind(1));
$("findPrev").addEventListener("click", () => stepFind(-1));
$("findClose").addEventListener("click", () => ($("findBar").hidden = true));

document.addEventListener("keydown", (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key.toLowerCase() === "o") { e.preventDefault(); pickAndOpen(); }
  else if (mod && e.key.toLowerCase() === "s") { e.preventDefault(); save(); }
  else if (mod && e.key.toLowerCase() === "f") { e.preventDefault(); openFind(); }
  else if (e.key === "F5" || (mod && e.key === "Enter")) { e.preventDefault(); validateNow(); }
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
