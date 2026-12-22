// The command palette (Ctrl+Shift+P), as the Java CommandPalette and PaletteSearch: plain text finds
// commands, # searches the bundled Peppol code lists and @ prepares one Peppol lookup or Directory
// search. Listing never runs anything and never touches the network; only the row the user runs does.
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const CODE_LIMIT = 50;
  const RECENT_LIMIT = 5;
  const SHORT_CODE = 24;
  const recent = []; // the commands run in this session, the latest first
  let rows = [];
  let selected = 0;
  let codes = null;

  const NO_INVOICE = "Open an invoice first";
  const invoice = () => (state.doc ? null : NO_INVOICE);

  // In the menus' order; each says in words why it cannot run now.
  function commands() {
    const c = [];
    const add = (title, keywords, keys, unavailable, run) => c.push({ title, keywords, keys, unavailable, run });
    add("Open invoice", "file factur-x pdf xml", "Ctrl+O", () => null, () => pickAndOpen());
    add("New test invoice (beta)", "file create generate sample credit note xrechnung zugferd factur-x peppol", "Ctrl+N", () => null, () => window.faktTestInvoice.open());
    add("Save changes", "file write", "Ctrl+S", () => invoice() || ($("saveBtn").disabled ? "There are no unsaved changes" : null), () => save());
    add("Save as", "file write copy", "Ctrl+Shift+S", invoice, () => saveXmlAs());
    add("Close invoice", "file", "", invoice, () => closeInvoice());
    add("Close result tab", "converted output", "Ctrl+W", () => (isOutput() ? null : "No result tab is selected"), () => closeTab(state.active));
    for (const [profile, label] of [["DEFAULT", "Auto"], ["FRANCE_CTC", "France CTC"]]) {
      add(`Validate · ${label}`, "check rules errors en16931 peppol bis", state.profile === profile ? "F5" : "", invoice, () => {
        state.profile = profile;
        $("profileSelect").value = profile;
        validateNow();
      });
    }
    add("Rule set", "choose validation version", "", () => invoice() || ($("versionGroup").hidden ? "Validate an invoice with several rule versions available" : null), () => {
      $("versionSelect").focus();
    });
    const reason = (key) => () => invoice() || (cachedReasons[key] ? cachedReasons[key][0].toUpperCase() + cachedReasons[key].slice(1) : null);
    add("Convert UBL to CII", "", "", reason("ublToCii"), () => convertSyntax("CII"));
    add("Convert CII to UBL", "", "", reason("ciiToUbl"), () => convertSyntax("UBL"));
    add("Convert to Factur-X / ZUGFeRD PDF", "cii ubl hybrid france germany", "", reason("toFacturx"), () => convertToPdf(false));
    add("Convert to ZUGFeRD XRECHNUNG PDF", "cii ubl hybrid germany public leitweg", "", reason("toXRechnung"), () => convertToPdf(true));
    add("Show the original PDF", "view tab page", "", () => invoice() || (isOutput() || state.doc.type !== "PDF" ? "Only a Factur-X file has one" : null), () => setMode("PDF"));
    add("Show the XML", "view tab editor source", "", invoice, () => setMode("XML"));
    add("Visualize from XML", "view tab render preview pdf", "", () => invoice() || (!isOutput() && cachedReasons.cdar ? "Not available for a CDAR message" : null), () => setMode("RENDERED"));
    add("Print", "pdf", "Ctrl+P", () => invoice() || printReason(), () => printDocument());
    add("Next tab", "switch", "Ctrl+Tab", invoice, () => selectTab((state.active + 1) % state.tabs.length));
    add("Find in XML", "search", "Ctrl+F", invoice, () => { setMode("XML"); openFind(); });
    add("Replace in XML", "search", "Ctrl+H", invoice, () => openFind(true));
    add("Collapse element", "xml fold close", "Ctrl+Shift+[", invoice, () => { setMode("XML"); xmlEditor.foldHere(); xmlEditor.focus(); });
    add("Expand element", "xml unfold open", "Ctrl+Shift+]", invoice, () => { setMode("XML"); xmlEditor.unfoldHere(); xmlEditor.focus(); });
    add("Collapse all elements", "xml fold close", "", invoice, () => { setMode("XML"); xmlEditor.foldAll(); });
    add("Expand all elements", "xml unfold open", "", invoice, () => { setMode("XML"); xmlEditor.unfoldAll(); });
    add("Pretty print XML", "format indent beautify", "", invoice, () => { setMode("XML"); $("formatBtn").click(); });
    add("Copy XML", "clipboard", "", invoice, () => copyXml());
    add("Peppol lookup", "open panel search participant directory smp", "Ctrl+L", () => null, () => window.faktPeppol.open("lookup"));
    add("Peppol code lists", "document types schemes processes", "", () => null, () => window.faktCodeLists.open());
    add("Save anonymized copy", "redact privacy share", "", () => invoice() || (cachedReasons.anonymize || null), () => saveAnonymizedCopy());
    for (const [id, label] of [["light", "Light"], ["dark", "Dark"], ["dimmed", "Dimmed"], ["christmas", "Christmas"]]) {
      add(`Theme: ${label}`, "appearance colour color mode", "", () => (theme() === id ? "In use" : null), () => setTheme(id));
    }
    add("Zoom in", "larger interface text size", "Ctrl+=", () => null, () => setAppZoom(appZoom + 0.1, true));
    add("Zoom out", "smaller interface text size", "Ctrl+-", () => null, () => setAppZoom(appZoom - 0.1, true));
    add("Reset zoom", "normal interface text size 100", "Ctrl+0", () => null, () => setAppZoom(1, true));
    add("Check for updates", "new version release download store", "", () => null, () => window.faktAbout.checkForUpdates());
    add("About Fakt-utils", "version license libraries", "", () => null, () => window.faktAbout.open());
    add("Exit", "quit close", "", () => null, () => tauri.window.getCurrentWindow().close());
    return c;
  }

  let cachedReasons = {};

  const words = (text) => text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);

  // 0 when a word of the query is missing; a word that starts the title counts most.
  function score(command, query) {
    if (!query) return 1;
    const title = command.title.toLowerCase();
    const titleWords = words(title);
    const keywords = words(command.keywords);
    let total = 0;
    for (const word of words(query)) {
      const best = titleWords[0].startsWith(word) ? 100
        : titleWords.some((p) => p.startsWith(word)) ? 60
        : keywords.some((p) => p.startsWith(word)) ? 30
        : word.length > 1 && title.includes(word) ? 20 : 0;
      if (best === 0) return 0;
      total += best;
    }
    return total;
  }

  function inOrder(title, query) {
    const text = title.toLowerCase();
    const letters = query.toLowerCase().replace(/\s+/g, "");
    let from = 0;
    for (const ch of letters) {
      const at = text.indexOf(ch, from);
      if (at < 0) return false;
      from = at + 1;
    }
    return letters.length > 1;
  }

  function recency(c) {
    const i = recent.indexOf(c.title);
    return i < 0 ? RECENT_LIMIT : Math.min(i, RECENT_LIMIT);
  }

  function commandRows(query) {
    const all = commands();
    let matches = all.map((c) => ({ c, s: score(c, query) })).filter((m) => m.s > 0);
    // Letters in order ("vldt" for Validate) help only when nothing matches better.
    if (!matches.length) matches = all.filter((c) => inOrder(c.title, query)).map((c) => ({ c, s: 1 }));
    const rowsOf = matches.map(({ c, s }) => ({
      title: c.title, detail: "", keys: c.keys, reason: c.unavailable(), s, c,
      run: () => { recent.splice(recent.indexOf(c.title) >>> 0, recent.includes(c.title) ? 1 : 0); recent.unshift(c.title); c.run(); },
    }));
    // A list of themes keeps the menu order; other searches rank by match, availability and recency.
    if (!rowsOf.every((r) => r.title.startsWith("Theme: "))) {
      rowsOf.sort((a, b) => b.s - a.s || (a.reason ? 1 : 0) - (b.reason ? 1 : 0) || recency(a.c) - recency(b.c));
    }
    return { rows: rowsOf, message: "No command matches. Start with # for a Peppol code, or @ to search Peppol." };
  }

  async function codeRows(query) {
    if (!query) return { rows: [], message: "Type a code or a name from the Peppol code lists, such as #0225 or #siret." };
    try {
      if (!codes) codes = await invoke("code_lists");
    } catch (e) {
      return { rows: [], message: `The code lists could not be read: ${e}` };
    }
    const lower = query.toLowerCase();
    const want = lower.trim().split(/\s+/);
    const found = [];
    for (const list of codes.lists) {
      for (const entry of list.entries) {
        if (!want.every((w) => entry.search.includes(w))) continue;
        const code = entry.code.toLowerCase();
        const rank = code === lower ? 0 : code.startsWith(lower) ? 1 : entry.name.toLowerCase().includes(lower) ? 2 : 3;
        found.push({ list, entry, rank });
      }
    }
    found.sort((a, b) => a.rank - b.rank);
    return {
      rows: found.slice(0, CODE_LIMIT).map(({ list, entry }) => {
        const named = entry.name.trim() && entry.name !== entry.code;
        const title = !named ? entry.code : entry.code.length <= SHORT_CODE ? `${entry.code} · ${entry.name}` : entry.name;
        return {
          title, detail: list.title + (entry.state === "Active" ? "" : ` · ${entry.state}`), keys: "", reason: null,
          run: async () => { await window.faktCodeLists.open(); window.faktCodeLists.showOnly(list.id, entry.code); },
        };
      }),
      message: "No code matches in the Peppol code lists.",
    };
  }

  function looksLikeParticipantId(input) {
    let s = input.trim();
    const prefix = "iso6523-actorid-upis::";
    if (s.toLowerCase().startsWith(prefix)) s = s.slice(prefix.length).trimStart();
    const m = /^(\d{4})\s*:\s*(\S+)$/.exec(s);
    return !!m && !/^\d{5}/.test(s);
  }

  function peppolRows(query) {
    if (!query) return { rows: [], message: "Type a participant ID, a company name or a VAT number. Nothing is sent until you press Enter." };
    const search = !looksLikeParticipantId(query);
    return {
      rows: [{
        title: search ? `Search the Peppol Directory for “${query}”` : `Look up ${query} in Peppol`,
        detail: "Sent when you press Enter", keys: "", reason: null,
        run: () => {
          if (search) {
            window.faktPeppol.open("directory");
            $("dirQuery").value = query;
            $("dirForm").requestSubmit();
          } else {
            window.faktPeppol.open("lookup");
            window.faktPeppol.lookup(query);
          }
        },
      }],
      message: "",
    };
  }

  let findRun = 0;
  async function refresh() {
    const mine = ++findRun;
    const text = $("paletteInput").value.trim();
    const result = text.startsWith("#") ? await codeRows(text.slice(1).trim())
      : text.startsWith("@") ? peppolRows(text.slice(1).trim())
      // VS Code's own prefix for commands is accepted, out of habit.
      : commandRows(text.startsWith(">") ? text.slice(1).trim() : text);
    if (mine !== findRun) return;
    rows = result.rows;
    selected = Math.max(0, rows.findIndex((r) => !r.reason));
    $("paletteRows").innerHTML = rows
      .map((r, i) => `<li role="option" data-i="${i}" class="${r.reason ? "off" : ""}${i === selected ? " sel" : ""}" aria-disabled="${!!r.reason}">
          <span class="p-title">${esc(r.title)}</span>
          ${r.detail ? `<span class="p-detail muted">${esc(r.detail)}</span>` : ""}
          ${r.reason ? `<span class="p-reason muted">${esc(r.reason)}</span>` : ""}
          ${r.keys ? `<kbd>${esc(r.keys)}</kbd>` : ""}
        </li>`)
      .join("");
    $("paletteMessage").textContent = rows.length ? "" : result.message;
    $("paletteMessage").hidden = rows.length > 0 || !result.message;
  }

  function move(dir) {
    if (!rows.length) return;
    let i = selected;
    for (let n = 0; n < rows.length; n++) {
      i = (i + dir + rows.length) % rows.length;
      if (!rows[i].reason) break;
    }
    selected = i;
    for (const li of document.querySelectorAll("#paletteRows li")) li.classList.toggle("sel", Number(li.dataset.i) === i);
    document.querySelector(`#paletteRows li[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
  }

  function runRow(i) {
    const r = rows[i];
    if (!r || r.reason) return;
    hide();
    r.run();
  }

  async function show() {
    closeMenus();
    if (state.doc) {
      await refreshReasons();
      cachedReasons = reasons;
    } else {
      cachedReasons = {};
    }
    $("palette").hidden = false;
    $("paletteInput").value = "";
    await refresh();
    $("paletteInput").focus();
  }

  function hide() {
    $("palette").hidden = true;
  }

  function toggle() {
    if ($("palette").hidden) show();
    else hide();
  }

  $("paletteInput").addEventListener("input", refresh);
  $("paletteInput").addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); move(1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); move(-1); }
    else if (e.key === "Enter") { e.preventDefault(); runRow(selected); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); hide(); }
  });
  $("paletteRows").addEventListener("click", (e) => {
    const li = e.target.closest("li[data-i]");
    if (li) runRow(Number(li.dataset.i));
  });
  $("palette").addEventListener("mousedown", (e) => {
    if (e.target === $("palette")) hide();
  });

  window.faktPalette = { toggle, show, hide };
})();
