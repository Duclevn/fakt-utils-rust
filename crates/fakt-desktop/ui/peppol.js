// Fakt-utils desktop: the Peppol lookup panel at the right of the work area (LookupPage,
// ParticipantLookupScreen, PeppolDetailsView and DirectoryResults in the Java app).
// Every lookup is live: the Rust commands peppol_lookup and directory_search ask the network,
// and only when Enter, Look up or Search is pressed.
"use strict";

(() => {
  const invoke = window.__TAURI__.core.invoke;
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const ico = (name, size = 14, cls = "") => (typeof icon === "function" ? icon(name, size, cls) : "");

  const ENVIRONMENTS = ["Production", "Test"];
  const SEPARATOR = "· ";
  const PAGE_SIZE = 20;
  const MAX_RESULTS = 1000;
  const MAX_PAGE_INDEX = MAX_RESULTS / PAGE_SIZE - 1;
  const EMPTY_TEXT = "Type a company name, a VAT number or a participant ID, such as 0208:0105477107. A participant ID is looked up live on the Peppol networks; other text searches the Peppol Directory.";
  const PRIVACY_TEXT = "A name, a VAT number or other text: that text, the country and the Billing invoice filter are sent to the Peppol Directory (directory.peppol.eu and test-directory.peppol.eu). A participant ID, or a result you open, is looked up live on the Production and Test networks instead: the SML is asked through DNS for a name made from a hash of the ID, the participant's SMP receives the ID, and checking the SMP certificates downloads revocation lists (CRLs) over plain HTTP. Nothing else from the open invoice leaves your computer.";
  const TABS = [
    { id: "overview", label: "Overview" },
    { id: "smp", label: "SMP & AP" },
    { id: "card", label: "Business Card", short: "Card" },
    { id: "documents", label: "Document types", short: "Documents" },
  ];
  const REGISTRATION = { Registered: "Registered", NotRegistered: "Not registered", LookupFailed: "Lookup failed" };
  const REGISTRATION_ICON = { Registered: "CHECK_ICON", NotRegistered: "NOT_REGISTERED_ICON", LookupFailed: "ERROR_ICON" };
  const DOC_SUPPORT = {
    Supported: ["Published by SMP", "supported", "CHECK_ICON"],
    NotSupported: ["Not published by SMP", "not-supported", "WARNING_ICON"],
    Checking: ["Checking SMP publication", "checking", "PENDING_ICON"],
    Unknown: ["Publication unknown", "unknown", "INFO_ICON"],
  };
  const ENDPOINT_SUPPORT = {
    Supported: ["Active AS4 v2 endpoint metadata available", "supported", "CHECK_ICON"],
    AvailableRequiresSelection: ["Active AS4 v2 endpoint metadata available; choose a process", "unknown", "INFO_ICON"],
    NotSupported: ["No matching active endpoint", "not-supported", "WARNING_ICON"],
    Checking: ["Checking process and endpoints", "checking", "PENDING_ICON"],
    Unknown: ["Process and endpoint unresolved", "unknown", "INFO_ICON"],
  };

  const peppol = {
    invoice: null,          // what peppol_invoice returned for the open invoice
    showing: null,          // null, "lookup" or "search"
    problem: null,
    lookup: null,           // { id, results: {env: result}, running, env, tab, fromSearch, checked }
    search: null,           // { text, country, billing, results, matches, pages, running, env, checked, more }
    lookupRun: 0,
    searchRun: 0,
    openRows: new Set(),    // the collapsible rows the user opened ("key") or closed ("!key")
  };

  // ------------------------------------------------------------------ helpers

  function looksLikeParticipantId(text) {
    let s = String(text || "").trim();
    if (s.toLowerCase().startsWith("iso6523-actorid-upis::")) s = s.slice(22).trimStart();
    return /^(\d{4})\s*:\s*(\S+)$/.test(s);
  }
  function normalizeId(text) {
    let s = String(text || "").trim();
    if (s.toLowerCase().startsWith("iso6523-actorid-upis::")) s = s.slice(22).trimStart();
    return s.replace(/^(\d{4})\s*:\s*/, "$1:");
  }
  const isSearchText = (t) => !!String(t || "").trim() && !looksLikeParticipantId(t);
  const plural = (n, one, many) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
  const results = (n) => plural(n, "result", "results");
  const quoted = (t) => `“${t}”`;
  const now = () => { const d = new Date(); return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`; };
  const has = (v) => v != null && String(v).trim() !== "";
  const orNa = (v) => (has(v) ? v : "Not available");

  function waitAdvice(seconds) {
    if (!(seconds > 0)) return "in a moment";
    if (seconds < 120) return `in ${plural(seconds, "second", "seconds")}`;
    const minutes = Math.floor((seconds + 59) / 60);
    if (minutes < 120) return `in ${plural(minutes, "minute", "minutes")}`;
    return `in ${plural(Math.floor((minutes + 59) / 60), "hour", "hours")}`;
  }

  function copyButton(value, subject) {
    return `<button type="button" class="peppol-copy-button" data-copy="${esc(value)}" title="Copy ${esc(subject)}" aria-label="Copy ${esc(subject)}">${ico("COPY_ICON", 14, "peppol-copy-icon")}</button>`;
  }

  let copiedTimer = 0;
  async function copy(value) {
    try { await navigator.clipboard.writeText(value); } catch { return; }
    $("peppolCopiedValue").textContent = value;
    const note = $("peppolCopied");
    note.hidden = false;
    note.classList.remove("fading");
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => {
      note.classList.add("fading");
      copiedTimer = setTimeout(() => { note.hidden = true; note.classList.remove("fading"); }, 200);
    }, 2500);
  }

  // ------------------------------------------------------------------ panel

  function open() {
    $("peppolPanel").hidden = false;
    document.body.classList.add("peppol-open");
    $("peppolField").focus();
    const inCard = place();
    fitTabs();
    if (typeof status === "function") {
      const hint = faktDialog.fill("Esc or {0} closes it.", keysText("Ctrl+L"));
      status(faktDialog.fill(inCard ? "Peppol lookup is open in place of the Document card. {0}" : "Peppol lookup is open beside the invoice. {0}", hint));
    }
  }

  // In a window too narrow to keep the Document card usable beside the panel, the panel takes the
  // card's place (lookupInInvoiceCard: a 440px card and the 348px panel at 100%).
  function place() {
    const panel = $("peppolPanel");
    const area = document.querySelector(".work-area");
    const inCard = !panel.hidden && !$("workspace").hidden && area.clientWidth < $("overview").offsetWidth + 440 + 348 + 32;
    const slot = inCard ? document.querySelector("#workspace .summary-canvas") : area;
    if (panel.parentElement !== slot) {
      const focused = panel.contains(document.activeElement) ? document.activeElement : null;
      slot.appendChild(panel);
      focused?.focus({ preventScroll: true });
    }
    document.body.classList.toggle("lookup-over-document", inCard);
    return inCard;
  }

  // Something of the document is asked for while the panel stands in its place: the panel closes.
  function leaveCard() {
    if (document.body.classList.contains("lookup-over-document")) close();
  }

  function close() {
    $("peppolPanel").hidden = true;
    document.body.classList.remove("peppol-open");
    $("peppolPrivacyNote").hidden = true;
    place();
  }

  // The button says what Enter will do, and the filters show only for search text.
  function updateMode() {
    const search = isSearchText($("peppolField").value);
    $("peppolSubmitLabel").textContent = search ? "Search" : "Look up";
    $("peppolSubmit").title = search
      ? "Search the Production and Test Peppol Directories"
      : "Query the Production and Test networks. Results are live.";
    $("peppolFilters").hidden = !search;
    $("peppolSubmit").disabled = search ? !!peppol.search?.running : !!peppol.lookup?.running;
  }

  function submit(text) {
    const t = String(text ?? $("peppolField").value).trim();
    $("peppolField").value = t;
    open();
    updateMode();
    if (!t) {
      peppol.problem = null;
      render();
      return;
    }
    if (looksLikeParticipantId(t)) lookup(t);
    else search(t);
  }

  // ------------------------------------------------------------------ participant lookup

  async function lookup(text, fromSearch = false, env = "Production") {
    const id = normalizeId(text);
    if (!id) return;
    if (!fromSearch) $("peppolField").value = id;
    const run = ++peppol.lookupRun;
    peppol.showing = "lookup";
    peppol.problem = null;
    peppol.lookup = { id, results: {}, running: true, env, tab: peppol.lookup?.tab || "overview", fromSearch, checked: "" };
    open();
    updateMode();
    render();
    try {
      const r = await invoke("peppol_lookup", {
        participant: id,
        documentType: peppol.invoice?.documentType || null,
        process: peppol.invoice?.process || null,
      });
      if (run !== peppol.lookupRun) return;
      for (const e of r.environments) peppol.lookup.results[e.environment] = e;
      peppol.lookup.id = r.participant || id;
      const times = r.environments.map((e) => e.checkedTime).filter(Boolean).sort();
      peppol.lookup.checked = `checked ${times[times.length - 1] || now()} in Production and Test`;
    } catch (e) {
      if (run !== peppol.lookupRun) return;
      peppol.showing = null;
      peppol.problem = String(e);
    } finally {
      if (run === peppol.lookupRun && peppol.lookup) peppol.lookup.running = false;
    }
    if (run !== peppol.lookupRun) return;
    const l = peppol.lookup;
    if (l && !l.results[l.env] && Object.keys(l.results).length) l.env = Object.keys(l.results)[0];
    updateMode();
    render();
    if (typeof status === "function" && l && peppol.showing === "lookup") {
      // "Peppol lookup of 0208:0000000000 finished: Production not registered, Test registered."
      // (ParticipantLookupScreen.lookupOutcome), each part in the window's language.
      const t = window.t || ((x) => x);
      const lang = window.faktI18n?.LANG || "en";
      const parts = ENVIRONMENTS.filter((n) => l.results[n])
        .map((n) => `${t(n)} ${t(REGISTRATION[l.results[n].status] || l.results[n].status).toLocaleLowerCase(lang)}`);
      status(`${t(`Peppol lookup of ${l.id} finished:`)} ${parts.join(", ")}.`);
    }
  }

  function resultHeading(title, statusText) {
    return `<div class="lookup-result-heading" role="text"><span class="utility-results-title">${esc(title)}</span><span class="lookup-result-checked">${esc(SEPARATOR + statusText)}</span></div>`;
  }

  function envCard(env, selected, stateText, stateIcon, stateClass, loading) {
    const sel = env === selected;
    return `<button type="button" class="peppol-environment-card environment-segment${sel ? " selected" : ""}" role="radio" aria-checked="${sel}" data-env="${env}" title="${esc(`${env}: ${stateText}`)}">
      <span class="peppol-environment-option${sel ? " selected" : ""}"><span class="env-radio"><span class="env-dot"></span></span>${env}</span>
      <span class="spacer"></span>
      <span class="peppol-environment-state">${loading ? `<span class="env-spinner" aria-hidden="true"></span>` : stateIcon ? ico(stateIcon, 14, `peppol-registration-icon ${stateClass}`) : ""}<span class="peppol-environment-state-text">${esc(stateText)}</span></span>
    </button>`;
  }

  function renderLookup() {
    const l = peppol.lookup;
    let html = "";
    if (l.fromSearch && peppol.search) {
      html += `<button type="button" class="directory-back-link" data-back>${ico("PREVIOUS_ICON", 14, "directory-back-glyph")}Directory results for ${esc(quoted(peppol.search.text))}</button>`;
    }
    html += resultHeading(l.id, l.running ? "checking Production and Test…" : l.checked);
    html += `<div class="peppol-environment-selector environment-segments" role="radiogroup" aria-label="Network">${ENVIRONMENTS.map((env) => {
      const r = l.results[env];
      if (!r) return envCard(env, l.env, l.running ? "Checking" : "Not checked", l.running ? null : "NOT_CHECKED_ICON", "peppol-registration-neutral", l.running);
      return envCard(env, l.env, REGISTRATION[r.status] || r.status, REGISTRATION_ICON[r.status] || "INFO_ICON",
        r.status === "Registered" ? "peppol-registration-registered" : "peppol-registration-neutral", false);
    }).join("")}</div>`;
    const result = l.results[l.env];
    html += `<div class="peppol-detail-surface">${detailTabs(result, l.tab)}<div class="peppol-detail-content">${detailContent(result, l.tab, l.running)}</div></div>`;
    if (!l.running && ENVIRONMENTS.every((e) => l.results[e]?.status === "NotRegistered")) {
      const value = l.id.replace(/^\d{4}:/, "").trim();
      html += `<div class="directory-suggestion"><span class="utility-message">Registered in neither network under this identifier.</span> <button type="button" class="directory-suggestion-link" data-search="${esc(value)}">Search the Peppol Directory for ${esc(value)}</button></div>`;
    }
    return html;
  }

  function detailTabs(result, selected) {
    const counts = {
      card: result ? String(result.businessEntities.length) : "0",
      documents: result ? String(result.documentTypes.length) : "0",
    };
    return `<div class="peppol-detail-tabs" role="tablist">${TABS.map((t) => {
      const count = counts[t.id];
      const label = count != null ? `${t.label} (${count})` : t.label;
      return `<button type="button" role="tab" class="peppol-detail-tab${t.id === selected ? " selected" : ""}" aria-selected="${t.id === selected}" data-tab="${t.id}" title="${esc(label)}"><span class="tab-name" data-full="${esc(t.label)}" data-short="${esc(t.short || t.label)}">${esc(t.label)}</span>${count != null ? `<span class="peppol-detail-tab-count">${count}</span>` : ""}</button>`;
    }).join("")}</div>`;
  }

  // A label column, then the value(s): PeppolInlineFlow.
  function line(label, value, valueClass = "", extra = "", column = "wide") {
    return `<div class="peppol-line peppol-line-${column}"><span class="peppol-sheet-label">${esc(label)}</span><span class="peppol-line-values"><span class="peppol-inline-value ${valueClass}">${esc(value)}</span>${extra}</span></div>`;
  }
  function supportLine(label, [text, style, iconName], reason) {
    return `<div class="peppol-line peppol-line-wide"><span class="peppol-sheet-label">${esc(label)}</span><span class="peppol-line-values">${ico(iconName, 16, `peppol-support-icon peppol-invoice-support-${style}`)}<span class="peppol-inline-value peppol-invoice-support-${style}">${esc(text)}</span>${has(reason) ? `<span class="peppol-inline-value peppol-inline-muted">${esc(reason)}</span>` : ""}</span></div>`;
  }

  function detailContent(r, tab, running) {
    if (!r) return `<div class="peppol-flat-sheet">${line("Status", running ? "Checking" : "Not checked")}</div>`;
    if (tab === "smp") return smpContent(r);
    if (tab === "card") return cardContent(r);
    if (tab === "documents") return documentsContent(r);
    const c = r.compatibility || { documentTypeStatus: "Unknown", processStatus: "Unknown" };
    let html = line("Registration", (REGISTRATION[r.status] || r.status) + (r.status === "LookupFailed" && has(r.message) ? ` — ${r.message}` : ""));
    html += supportLine("Document type support", DOC_SUPPORT[c.documentTypeStatus] || DOC_SUPPORT.Unknown, "");
    html += supportLine("Process / endpoint", ENDPOINT_SUPPORT[c.processStatus] || ENDPOINT_SUPPORT.Unknown, c.processReason);
    if (has(c.matchedRegistration)) html += line("Matched registration", c.matchedRegistration, "peppol-inline-identifier");
    if (has(c.requestedProcess)) html += line("Requested process", c.requestedProcess, "peppol-inline-identifier");
    html += line("Checked", r.checkedAt);
    if (has(r.message)) html += line("Result", r.message);
    html += line("Discovery", r.available ? "SML/SMP metadata returned." : "No SML/SMP metadata was returned.");
    return `<div class="peppol-flat-sheet">${html}</div>`;
  }

  // A collapsible flat row (TitledPane): built open or closed, toggled in place.
  function flatRow(key, heading, body, openByDefault = false, extraClass = "") {
    const opened = peppol.openRows.has(key) ? true : peppol.openRows.has(`!${key}`) ? false : openByDefault;
    return `<div class="peppol-document-pane${extraClass}${opened ? " expanded" : ""}" data-row="${esc(key)}">
      <button type="button" class="peppol-document-header" aria-expanded="${opened}">${ico(opened ? "DOWN_ICON" : "NEXT_ICON", 14, "peppol-document-chevron")}${heading}</button>
      <div class="peppol-document-body">${body}</div>
    </div>`;
  }

  function statusBadge(status, style) {
    return `<span class="peppol-endpoint-status peppol-endpoint-status-${esc(style)}">${esc(status)}</span>`;
  }

  function smpContent(r) {
    if (!r.available) return `<div class="peppol-flat-sheet">${line("Discovery", "No SML/SMP metadata was returned.", "", "", "detail")}</div>`;
    let html = `<div class="peppol-flat-sheet"><div class="peppol-flat-title">Discovery</div>`;
    html += line("SML DNS", orNa(r.smlDnsZone), "", "", "detail");
    html += line("SMP", orNa(r.smpUrl), "peppol-inline-identifier", has(r.smpUrl) ? copyButton(r.smpUrl, "SMP URL") : "", "detail");
    html += `</div><div class="peppol-flat-divider"></div>`;
    const ap = r.accessPoint;
    const apHint = ap && ap.certificateValidUntil ? `valid until ${ap.certificateValidUntil}` : "";
    const apHeading = `<span class="peppol-document-name">Access Point</span>${ap ? statusBadge(ap.status, ap.statusStyle) : ""}<span class="spacer"></span>${apHint ? `<span class="peppol-document-count">${esc(apHint)}</span>` : ""}`;
    let apBody = "";
    if (!ap) apBody = line("Details", "Not available", "", "", "detail");
    else {
      if (has(ap.endpointUrl)) apBody += line("URL", ap.endpointUrl, "peppol-inline-identifier", copyButton(ap.endpointUrl, "Endpoint URL"), "detail");
      const opt = (label, v) => (has(v) ? line(label, v, "", "", "detail") : "");
      apBody += opt("Transport profile", ap.transportProfile) + opt("Certificate", ap.certificateSubject) + opt("Issuer", ap.certificateIssuer)
        + opt("Valid", ap.certificatePeriod) + opt("Technical contact", ap.technicalContact) + opt("Technical information", ap.technicalInformation)
        + opt("Service description", ap.serviceDescription) + opt("Service period", ap.servicePeriod);
    }
    html += flatRow(`ap:${r.environment}`, apHeading, `<div class="peppol-document-sheet">${apBody}</div>`, true);
    const smpHeading = `<span class="peppol-document-name">SMP signing certificate</span><span class="spacer"></span>${has(r.signingCertificateHint) ? `<span class="peppol-document-count">${esc(r.signingCertificateHint)}</span>` : ""}`;
    let smpBody = "";
    if (!r.signingCertificates.length) smpBody = line("Certificate details", "SMP signing certificate details unavailable.", "", "", "detail");
    r.signingCertificates.forEach((c, i) => {
      if (i > 0) smpBody += `<div class="peppol-sheet-divider"></div>`;
      if (r.signingCertificates.length > 1) smpBody += `<div class="peppol-flat-title">Certificate ${i + 1}</div>`;
      smpBody += line("Subject", orNa(c.subject), "", "", "detail") + line("Issuer", orNa(c.issuer), "", "", "detail")
        + line("Serial number", serial(c.serialNumber), "", "", "detail")
        + (has(c.validPeriod) ? line("Valid", c.validPeriod, "", "", "detail") : "")
        + line("Public key", orNa(c.publicKey).replace(/^(.*) (\d+) bits$/, "$1 ($2 bits)"), "", "", "detail")
        + line("Signature algorithm", orNa(c.signatureAlgorithm), "", "", "detail");
    });
    html += flatRow(`smp:${r.environment}`, smpHeading, `<div class="peppol-document-sheet">${smpBody}</div>`);
    return html;
  }

  function serial(value) {
    if (!has(value)) return "Not available";
    try { return /^\d+$/.test(value) ? `${value} / 0x${BigInt(value).toString(16)}` : value; } catch { return value; }
  }

  function languageName(code) {
    try { return new Intl.DisplayNames(["en"], { type: "language" }).of(code) || code.toUpperCase(); } catch { return code.toUpperCase(); }
  }

  function cardContent(r) {
    if (!r.businessEntities.length) return `<div class="peppol-flat-sheet">${line("Business Card", "No Business Card information was returned.", "", "", "detail")}</div>`;
    return r.businessEntities.map((b, i) => {
      let html = i > 0 ? `<div class="peppol-flat-divider"></div>` : "";
      html += `<div class="peppol-flat-sheet">`;
      for (const n of b.names) html += line(has(n.language) ? `Name (${languageName(n.language)})` : "Name", n.value, "peppol-inline-strong", "", "detail");
      if (has(b.countryCode)) html += line("Country", b.countryName || b.countryCode, "", "", "detail");
      if (has(b.registrationDate)) html += line("Registration date", formatDate(b.registrationDate), "", "", "detail");
      return html + `</div>`;
    }).join("");
  }

  function formatDate(iso) {
    const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(iso);
    if (!m) return iso;
    const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
    return d.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });
  }

  function documentsContent(r) {
    if (!r.documentTypes.length) return line("", "No document type details returned.");
    return `<div class="peppol-document-list">${r.documentTypes.map((d, i) => {
      const heading = `<span class="peppol-document-name-box"><span class="peppol-document-name">${esc(d.mainName)}</span>${has(d.nameRemainder) ? `<span class="peppol-document-remainder">${esc(d.nameRemainder)}</span>` : ""}</span>`
        + (d.thisInvoice ? `<span class="peppol-this-invoice">This invoice</span>` : "")
        + `<span class="spacer"></span>`
        + (d.processCount > 1 ? `<span class="peppol-document-count">${esc(d.processCountText)}</span>` : "")
        + `<span class="peppol-document-dot-column">${has(d.status) ? `<span class="peppol-document-dot peppol-document-dot-${esc(d.statusStyle)}" title="${esc(d.status)}"></span>` : ""}</span>`;
      let body = line("Identifier", orNa(d.value), "peppol-inline-identifier peppol-sheet-value",
        (has(d.scheme) ? `<span class="peppol-inline-value peppol-inline-muted">${esc(d.scheme)}</span>` : "") + copyButton(d.documentType, "document identifier"), "sheet");
      if (!d.processes.some((p) => p.endpoints.length)) {
        body += `<div class="peppol-document-empty">${esc(d.metadataNote || "No endpoint metadata was returned for this document type.")}</div>`;
      } else {
        for (const p of d.processes) {
          body += `<div class="peppol-sheet-divider"></div>`;
          const one = p.endpoints.length === 1;
          const first = p.endpoints[0] || {};
          body += line("Process", orNa(first.processValue ?? p.process), "peppol-sheet-value",
            (has(first.processScheme) ? `<span class="peppol-inline-value peppol-inline-muted">${esc(first.processScheme)}</span>` : "")
            + (one ? statusBadge(first.status, first.statusStyle) : ""), "sheet");
          for (const e of p.endpoints) {
            let extra = has(e.endpointUrl) ? copyButton(e.endpointUrl, "endpoint URL") : "";
            if (has(e.transportProfile)) extra += `<span class="peppol-inline-value peppol-inline-muted">${esc(e.transportProfile)}</span>`;
            if (has(e.serviceActiveFrom)) extra += `<span class="peppol-inline-value peppol-inline-muted">active from ${esc(e.serviceActiveFrom)}</span>`;
            if (has(e.serviceExpiresAt)) extra += `<span class="peppol-inline-value peppol-inline-muted">expires ${esc(e.serviceExpiresAt)}</span>`;
            if (!one) extra += statusBadge(e.status, e.statusStyle);
            body += line("Endpoint", orNa(e.endpointUrl), "peppol-inline-identifier peppol-sheet-value", extra, "sheet");
          }
        }
      }
      return flatRow(`doc:${r.environment}:${d.documentType}`, heading, `<div class="peppol-document-sheet">${body}</div>`, false, i === 0 ? " peppol-document-pane-first" : "");
    }).join("")}</div>`;
  }

  // ------------------------------------------------------------------ Directory search

  async function search(text) {
    text = String(text ?? "").trim();
    if (!text) return;
    const country = $("dirCountry").value || "";
    const billing = $("dirBilling").checked;
    const run = ++peppol.searchRun;
    peppol.showing = "search";
    peppol.problem = null;
    peppol.search = { text, country, billing, results: {}, matches: {}, pages: {}, running: true, env: "Production", checked: "", more: {} };
    open();
    updateMode();
    render();
    const s = peppol.search;
    await Promise.all(ENVIRONMENTS.map(async (environment) => {
      let r;
      try {
        r = await invoke("directory_search", { text, country: country || null, billingOnly: billing, page: 0, environment });
      } catch (e) {
        r = { environment, status: "Failed", message: String(e), matches: [], totalCount: 0 };
      }
      if (run !== peppol.searchRun) return;
      s.results[environment] = r;
      s.matches[environment] = r.matches || [];
      s.pages[environment] = 1;
      if (r.checkedTime && (!s.checkedTime || r.checkedTime > s.checkedTime)) s.checkedTime = r.checkedTime;
      render();
    }));
    if (run !== peppol.searchRun) return;
    s.running = false;
    s.checked = `searched ${s.checkedTime || now()}`;
    // Production first, unless only Test found something.
    const found = (e) => s.results[e]?.status === "Found" && s.results[e].totalCount > 0;
    s.env = !found("Production") && found("Test") ? "Test" : "Production";
    updateMode();
    render();
    if (typeof status === "function") {
      const parts = ENVIRONMENTS.map((e) => {
        const r = s.results[e];
        if (!r) return "";
        const tr = window.t || ((x) => x);
        return tr(r.status === "Found" ? `${results(r.totalCount)} in ${e}` : r.status === "RateLimited" ? `asked to wait in ${e}` : `failed in ${e}`);
      }).filter(Boolean);
      status(`Peppol Directory search for ${quoted(text)} finished: ${parts.join(", ")} (Directory data, not checked live).`);
    }
  }

  function hasMore(r, pages) {
    return !!r && r.status === "Found" && r.matches.length > 0 && pages > 0 && pages <= MAX_PAGE_INDEX && pages * PAGE_SIZE < r.servableCount;
  }

  async function loadMore(env) {
    const s = peppol.search;
    if (!s || s.more[env] === "loading") return;
    s.more[env] = "loading";
    render();
    const run = peppol.searchRun;
    let r;
    try {
      r = await invoke("directory_search", { text: s.text, country: s.country || null, billingOnly: s.billing, page: s.pages[env], environment: env });
    } catch (e) {
      r = { status: "Failed", message: String(e), matches: [] };
    }
    if (run !== peppol.searchRun) return;
    if (r.status === "Found") {
      s.matches[env] = s.matches[env].concat(r.matches);
      s.pages[env] += 1;
      delete s.more[env];
    } else {
      s.more[env] = r.status === "RateLimited"
        ? `The Peppol Directory asks to wait before it sends more results. Try again ${waitAdvice(r.retryAfterSeconds)}.`
        : `More results could not be loaded. ${r.message || ""}`.trim();
    }
    render();
  }

  function tileState(r, loading) {
    if (!r) return loading ? "Searching" : "Not searched";
    return r.status === "Found" ? results(r.totalCount) : r.status === "RateLimited" ? "Asked to wait" : "Search failed";
  }

  function stateBox(text, cls = "") {
    return `<div class="directory-state ${cls}">${esc(text).replace(/\n/g, "<br>")}</div>`;
  }

  function renderSearch() {
    const s = peppol.search;
    let html = `<div class="lookup-result-heading" role="text"><span class="utility-results-title">Directory results for ${esc(quoted(s.text))}</span><span class="lookup-result-checked">${esc(SEPARATOR + (s.running ? "searching…" : s.checked))}</span></div>`;
    html += `<div class="directory-note">${ico("INFO_ICON", 14, "directory-note-icon")}<span class="directory-note-text"><span class="directory-note-title">From the Peppol Directory,</span> which can lag behind the SMP. Open a result or search an exact participant ID for live data.</span></div>`;
    html += `<div class="peppol-environment-selector environment-segments" role="radiogroup" aria-label="Directory">${ENVIRONMENTS.map((env) => {
      const r = s.results[env];
      return envCard(env, s.env, tileState(r, s.running && !r), null, "", s.running && !r);
    }).join("")}</div>`;
    const env = s.env;
    const r = s.results[env];
    if (!r) return html + stateBox(s.running ? `Searching the ${env} Peppol Directory…` : `The ${env} Peppol Directory was not searched.`);
    if (r.status === "Failed") return html + stateBox(`Could not search the ${env} Peppol Directory. This says nothing about whether a participant is registered.${has(r.message) ? `\n${r.message}` : ""}`, "directory-state-failed");
    if (r.status === "RateLimited") return html + stateBox(`The ${env} Peppol Directory asks to wait before searching again. Search again ${waitAdvice(r.retryAfterSeconds)}.`, "directory-state-wait");
    const matches = s.matches[env] || [];
    if (!matches.length) {
      const where = s.country ? ` in ${countryLabel(s.country)}` : "";
      let box = `<div class="directory-state"><div class="directory-state-title">No participant in the ${env} Peppol Directory matches ${esc(quoted(s.text))}${esc(where)}${s.billing ? " and receives Billing invoices." : "."}</div>
        <div class="utility-message">Not every Peppol participant publishes its details to the Directory. If you know the participant ID, look it up directly.</div>`;
      if (s.country || s.billing) box += `<button type="button" class="link-button" data-widen="${s.country ? "country" : "billing"}">${s.country ? "Search all countries" : "Search without the invoice filter"}</button>`;
      return html + box + `</div>`;
    }
    html += `<div class="directory-result-list">${matches.map(matchRow).join("")}</div>`;
    const loading = s.more[env] === "loading";
    const next = Math.max(0, Math.min(r.servableCount - s.pages[env] * PAGE_SIZE, PAGE_SIZE));
    html += `<div class="directory-footer-box"><div class="directory-footer"><span class="directory-count">Showing ${matches.length.toLocaleString("en-US")} of ${results(r.totalCount)}</span><span class="spacer"></span>${hasMore(r, s.pages[env]) ? `<button type="button" class="link-button" data-more="${env}"${loading ? " disabled" : ""}>${loading ? "Loading…" : `Show ${next} more`}</button>` : ""}</div>`;
    if (s.more[env] && !loading) html += `<div class="utility-message utility-message-error directory-more-problem">${esc(s.more[env])}</div>`;
    if (!hasMore(r, s.pages[env]) && r.totalCount > MAX_RESULTS && matches.length >= MAX_RESULTS) {
      html += `<div class="utility-message">The Peppol Directory serves the first ${MAX_RESULTS.toLocaleString("en-US")} results only. Add words or a country to narrow the search.</div>`;
    }
    return html + `</div>`;
  }

  function matchRow(m) {
    const openable = !m.participantId.includes("::") && looksLikeParticipantId(m.participantId);
    const name = has(m.name) ? `<span class="directory-result-name">${esc(m.name)}</span>` : `<span class="directory-result-name-missing">No name published</span>`;
    const types = plural(m.documentTypeCount, "document type", "document types");
    return `<div class="directory-result-row">
      <button type="button" class="directory-result-open" data-open="${esc(m.participantId)}"${openable ? "" : " disabled"} title="${esc(openable ? `Look up ${m.participantId}` : "The lookup supports ISO 6523 participant identifiers only.")}">
        <span class="directory-country-chip">${esc(m.countryCode || "–")}</span>
        <span class="directory-result-text">${name}<span class="directory-result-meta"><span class="directory-result-id">${esc(m.participantId)}</span><span class="directory-pill ${m.billingInvoice ? "directory-pill-billing" : "directory-pill-missing"}">${m.billingInvoice ? "Billing invoice" : "No Billing invoice listed"}</span><span class="directory-result-types">${esc(types)}</span></span></span>
        ${ico("NEXT_ICON", 16, "directory-result-chevron")}
      </button>${copyButton(m.participantId, "participant ID")}
    </div>`;
  }

  // ------------------------------------------------------------------ render

  function render() {
    const box = $("peppolResults");
    if (peppol.showing === "search" && peppol.search) box.innerHTML = renderSearch();
    else if (peppol.showing === "lookup" && peppol.lookup) box.innerHTML = renderLookup();
    else {
      box.innerHTML = peppol.problem
        ? `<div class="utility-message utility-message-error">${esc(peppol.problem)}</div><div class="utility-empty-state">Nothing was looked up. Correct the text and press Enter.</div>`
        : `<div class="utility-empty-state">${esc(EMPTY_TEXT)}</div>`;
    }
    fitTabs();
    // Again once the window's language has replaced the English words.
    requestAnimationFrame(() => { fitTabs(); fitEnvironments(); });
  }

  // The tabs never wrap: counts give way first, then the shorter names (TabStrip).
  function fitTabs() {
    const strip = document.querySelector("#peppolResults .peppol-detail-tabs");
    if (!strip || !strip.clientWidth) return;
    strip.classList.remove("no-counts");
    // The names in the window's language: measured as the English ones, the longer French or German
    // names were cut once translated.
    const t = window.t || ((x) => x);
    for (const n of strip.querySelectorAll(".tab-name")) n.textContent = t(n.dataset.full);
    if (strip.scrollWidth <= strip.clientWidth + 1) return;
    strip.classList.add("no-counts");
    if (strip.scrollWidth <= strip.clientWidth + 1) return;
    for (const n of strip.querySelectorAll(".tab-name")) n.textContent = t(n.dataset.short);
  }

  // An environment card holds its name and its state on one line, or the state under the name when the card
  // is too narrow for the longer of its state and "Not registered"; both cards of a row do the same
  // (PeppolEnvironmentSelector.EnvironmentCard).
  function fitEnvironments() {
    const t = window.t || ((x) => x);
    for (const row of document.querySelectorAll("#peppolResults .environment-segments")) {
      row.classList.remove("stacked");
      const stack = [...row.querySelectorAll(".peppol-environment-card")].some((card) => {
        const name = card.querySelector(".peppol-environment-option");
        const state = card.querySelector(".peppol-environment-state");
        const text = card.querySelector(".peppol-environment-state-text");
        if (!name || !state || !card.clientWidth) return false;
        const probe = document.createElement("span");
        probe.className = "peppol-environment-state-text";
        probe.style.cssText = "position:absolute;visibility:hidden;white-space:nowrap";
        probe.textContent = t("Not registered");
        probe.dataset.noI18n = "";
        state.appendChild(probe);
        const longest = Math.max(text ? text.offsetWidth : 0, probe.offsetWidth);
        probe.remove();
        const style = getComputedStyle(card);
        const needed = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + name.offsetWidth
          + 2 * (parseFloat(style.columnGap) || 8) + (state.offsetWidth - (text ? text.offsetWidth : 0)) + longest;
        return needed > card.clientWidth;
      });
      row.classList.toggle("stacked", stack);
    }
  }
  new ResizeObserver(() => { fitTabs(); fitEnvironments(); }).observe($("peppolPanel"));

  function countryLabel(code) {
    const o = [...$("dirCountry").options].find((x) => x.value === code);
    return o ? o.textContent : code;
  }

  // ------------------------------------------------------------------ the open invoice

  async function refreshInvoice(path, xml) {
    peppol.invoice = null;
    if (!path) {
      if (typeof setParties === "function") setParties(null);
      return;
    }
    try {
      peppol.invoice = await invoke("peppol_invoice", { path, xml });
    } catch {
      return;
    }
    if (typeof setParties === "function") setParties(peppol.invoice.parties);
    if (peppol.showing === "lookup") render();
  }

  // ------------------------------------------------------------------ wiring

  $("peppolResults").addEventListener("click", (ev) => {
    const t = ev.target.closest("button");
    if (!t) return;
    if (t.dataset.copy != null) return copy(t.dataset.copy);
    if (t.dataset.env) {
      if (peppol.showing === "search") peppol.search.env = t.dataset.env;
      else peppol.lookup.env = t.dataset.env;
      return render();
    }
    if (t.dataset.tab) { peppol.lookup.tab = t.dataset.tab; return render(); }
    if (t.classList.contains("peppol-document-header")) {
      const pane = t.closest(".peppol-document-pane");
      const key = pane.dataset.row;
      const opened = !pane.classList.contains("expanded");
      peppol.openRows.delete(key);
      peppol.openRows.delete(`!${key}`);
      peppol.openRows.add(opened ? key : `!${key}`);
      pane.classList.toggle("expanded", opened);
      t.setAttribute("aria-expanded", String(opened));
      t.querySelector(".peppol-document-chevron").outerHTML = ico(opened ? "DOWN_ICON" : "NEXT_ICON", 14, "peppol-document-chevron");
      return;
    }
    if (t.dataset.open) return lookup(t.dataset.open, true, peppol.search?.env || "Production");
    if (t.dataset.back != null) {
      peppol.showing = "search";
      $("peppolField").value = peppol.search.text;
      updateMode();
      return render();
    }
    if (t.dataset.search) {
      $("peppolField").value = t.dataset.search;
      updateMode();
      return search(t.dataset.search);
    }
    if (t.dataset.more) return loadMore(t.dataset.more);
    if (t.dataset.widen) {
      if (t.dataset.widen === "country") $("dirCountry").value = "";
      else $("dirBilling").checked = false;
      return search(peppol.search.text);
    }
  });

  // A changed filter searches again only while the field still holds the shown search's text.
  function filtersChanged() {
    const s = peppol.search;
    if (peppol.showing === "search" && s && isSearchText($("peppolField").value) && $("peppolField").value.trim() === s.text) search(s.text);
  }
  $("dirCountry").addEventListener("change", filtersChanged);
  $("dirBilling").addEventListener("change", filtersChanged);
  $("peppolField").addEventListener("input", updateMode);
  $("peppolClose").addEventListener("click", close);
  $("peppolForm").addEventListener("submit", (ev) => {
    ev.preventDefault();
    submit($("peppolField").value);
  });
  $("peppolPrivacy").addEventListener("click", () => {
    const note = $("peppolPrivacyNote");
    note.textContent = PRIVACY_TEXT;
    note.hidden = !note.hidden;
  });
  $("peppolPrivacy").title = PRIVACY_TEXT;
  document.addEventListener("keydown", (ev) => {
    const mod = ev.ctrlKey || ev.metaKey;
    if (mod && ev.key.toLowerCase() === "l") {
      ev.preventDefault();
      $("peppolPanel").hidden ? open() : close();
    } else if (ev.key === "Escape" && !$("peppolPanel").hidden) {
      if (!$("peppolPrivacyNote").hidden) $("peppolPrivacyNote").hidden = true;
      else close();
    }
  });

  invoke("country_list").then((list) => {
    const select = $("dirCountry");
    // Country names in the chosen language, as Java's CountryNames.label: "FR - France".
    const lang = window.faktI18n?.LANG || "en";
    let names = null;
    try { if (lang !== "en") names = new Intl.DisplayNames([lang], { type: "region" }); } catch (_) { names = null; }
    const label = (code, name) => { try { return (names && names.of(code)) || name; } catch (_) { return name; } };
    const rows = list.map(([code, name]) => [code, label(code, name)]);
    if (names) rows.sort((a, b) => a[1].localeCompare(b[1], lang));
    for (const [code, name] of rows) select.insertAdjacentHTML("beforeend", `<option value="${esc(code)}" data-no-i18n>${esc(`${code} - ${name}`)}</option>`);
  }).catch(() => {});

  updateMode();
  render();
  new ResizeObserver(() => place()).observe(document.querySelector(".work-area"));
  new MutationObserver(() => place()).observe($("workspace"), { attributes: true, attributeFilter: ["hidden"] });

  window.faktPeppol = { refreshInvoice, open, close, leaveCard, lookup: (id) => lookup(id), submit, looksLikeParticipantId };
})();
