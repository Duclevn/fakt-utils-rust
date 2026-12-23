// The Java app's window frame and fixed parts: the top bar (menus, Peppol search, theme, window
// buttons), the icons, the Overview column, the Validate button's label and the drawer toggle.
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

  // <svg data-icon="NAME"> takes the Java icon's path.
  function paintIcons(root = document) {
    for (const svg of root.querySelectorAll("svg[data-icon]")) {
      if (svg.dataset.painted) continue;
      svg.setAttribute("viewBox", "0 0 24 24");
      if (!svg.getAttribute("width")) { svg.setAttribute("width", "16"); svg.setAttribute("height", "16"); }
      svg.setAttribute("aria-hidden", "true");
      svg.innerHTML = `<path d="${ICONS[svg.dataset.icon] || ""}"/>`;
      svg.dataset.painted = "1";
    }
  }
  paintIcons();
  $("barLookupIcon").setAttribute("d", ICONS.SEARCH_ICON);
  $("winCloseIcon").setAttribute("d", ICONS.CLOSE_ICON);

  // Window buttons: the window has no system frame, as the Java app's combined header.
  const win = tauri.window.getCurrentWindow();
  async function refreshMaximize() {
    const max = await win.isMaximized().catch(() => false);
    $("winMaxIcon").setAttribute("d", max ? ICONS.RESTORE_ICON : ICONS.MAXIMIZE_ICON);
    $("winMax").title = max ? "Restore" : "Maximize";
  }
  $("winMin").addEventListener("click", () => win.minimize());
  $("winMax").addEventListener("click", async () => { await win.toggleMaximize(); refreshMaximize(); });
  $("winClose").addEventListener("click", () => win.close());
  win.onResized(() => refreshMaximize());
  refreshMaximize();
  $("topBar").addEventListener("dblclick", (e) => {
    if (e.target.closest("button,input,.menu")) return;
    win.toggleMaximize().then(refreshMaximize);
  });

  // The Peppol search field in the middle of the bar.
  $("barLookupForm").addEventListener("submit", (e) => {
    e.preventDefault();
    window.faktPeppol?.submit($("barLookup").value);
  });

  // The theme button shows the theme in use: a sun, a half moon, a moon or a snowflake.
  function refreshThemeButton() {
    const t = document.documentElement.dataset.theme || "light";
    const name = { light: "SUN_ICON", dimmed: "DIMMED_ICON", dark: "MOON_ICON", christmas: "SNOWFLAKE_ICON" }[t] || "SUN_ICON";
    $("themeBtn").innerHTML = `<svg class="top-bar-theme-glyph" viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="${ICONS[name]}"/></svg>`;
  }
  new MutationObserver(refreshThemeButton).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  refreshThemeButton();

  // "Validate · Auto" or "Validate · France CTC".
  function refreshValidateLabel() {
    $("validateLabel").textContent = `Validate · ${state.profile === "FRANCE_CTC" ? "France CTC" : "Auto"}`;
  }
  refreshValidateLabel();

  // The drawer under the document: its line only, or the findings too.
  function setDrawer(open) {
    $("drawer").classList.toggle("open", open);
    $("findings").hidden = !open;
    $("filters").hidden = true;
    $("drawerToggle").innerHTML = icon(open ? "DOWN_ICON" : "UP_ICON", 16);
    $("drawerToggle").title = open ? "Hide validation" : "Show validation";
    // Closing returns a maximized drawer to its usual height (ValidationDrawer.collapse).
    if (!open) $("drawer").classList.remove("maximized");
    showMaximize();
    if (typeof renderReport === "function" && state.report) renderReport();
  }
  // Maximize: the findings take the Document column's height, the document hides behind them; Restore
  // gives it back (ValidationDrawer.toggleMaximize).
  function showMaximize() {
    const open = $("drawer").classList.contains("open");
    const max = $("drawer").classList.contains("maximized");
    $("drawerMax").hidden = !open;
    $("drawerMax").innerHTML = icon(max ? "RESTORE_ICON" : "MAXIMIZE_ICON", 16);
    $("drawerMax").title = max ? "Return the validation results to their usual height" : "Give the validation results the height of the Document column";
    $("drawerMax").setAttribute("aria-label", max ? "Restore" : "Maximize");
  }
  // A finding that has a place in the XML needs the document in sight again.
  function restoreDrawer() {
    $("drawer").classList.remove("maximized");
    showMaximize();
  }
  $("drawerMax").addEventListener("click", () => {
    if (!$("drawer").classList.contains("open")) return;
    $("drawer").classList.toggle("maximized");
    showMaximize();
  });
  $("drawerToggle").addEventListener("click", () => setDrawer(!$("drawer").classList.contains("open")));
  $("drawerTitle").addEventListener("click", () => setDrawer(!$("drawer").classList.contains("open")));
  setDrawer(false);

  // InvoiceOverview: Invoice, Amounts, Seller, Buyer and Format and profile.
  let overviewToken = 0;
  async function renderOverview() {
    const box = $("overview");
    if (!state.doc) { box.innerHTML = ""; return; }
    const token = ++overviewToken;
    let o;
    try {
      const tab = activeTab();
      const output = tab?.kind === "output";
      // A converted output is named by its syntax (Java's GeneratedXmlTabState.formatName: "UBL XML").
      o = await invoke("invoice_overview", { xml: xmlText(), format: output ? `${tab.syntax} XML` : state.doc.format, path: output ? null : state.path });
    } catch (_) {
      return;
    }
    if (token !== overviewToken) return;
    // The profile badge follows the selected document (refreshProfileBadge).
    $("docFormat").textContent = o.profile || "";
    $("docFormat").hidden = !o.profile;
    // A country in the window's language, and a type code's name from the Java bundle (InvoiceOverview).
    const lang = window.faktI18n?.LANG || "en";
    const localized = (r) => {
      const v = String(r.value ?? "");
      if (lang === "en") return v;
      let m = /^(.*) \(([A-Z]{2})\)$/.exec(v);
      if (m && r.label === "Country") {
        try { return `${new Intl.DisplayNames([lang], { type: "region" }).of(m[2]) || m[1]} (${m[2]})`; } catch (_) { return v; }
      }
      m = /^(\w+) \((.+)\)$/.exec(v);
      if (m && r.label === "Type code") return `${m[1]} (${window.faktI18n.t(m[2])})`;
      return v;
    };
    const rows = (list) => `<dl class="overview-rows">${list.map((r) =>
      `<dt${r.hint ? ` title="${esc(r.hint)}"` : ""}>${esc(r.label)}</dt><dd class="${r.strong ? "strong" : ""}">${esc(localized(r))}</dd>`).join("")}</dl>`;
    const section = (iconName, title, body, action = "", note = "", warning = false) =>
      `<section class="overview-section"><div class="overview-section-head">${icon(iconName, 16, "overview-glyph")}<span class="overview-section-title">${esc(title)}</span>${action}</div>${body}${note ? `<p class="overview-note peppol-action-reason${warning ? " peppol-action-reason-warning" : ""}">${warning ? icon("WARNING_ICON", 14, "chip-icon-warning") : ""}<span>${esc(note)}</span></p>` : ""}</section>`;
    const party = (p, iconName) => {
      let action = "";
      {
        if (p.searchName) {
          action = `<button class="overview-party-lookup" data-dir-search="${esc(p.searchName)}" title="Put this name in the Peppol search. Nothing is sent until you press Search.">${icon("SEARCH_ICON", 16)}Search Directory</button>`;
        } else {
          action = `<button class="overview-party-lookup" data-party-lookup="${esc(p.identifier)}" title="${esc(p.lookup ? `Look up ${p.identifier} on the Peppol networks` : p.reason)}"${p.lookup ? "" : " disabled"}>${icon("SEARCH_ICON", 16)}Peppol lookup</button>`;
        }
      }
      return section(iconName, p.party, rows(p.rows), action, p.lookup ? "" : p.reason, !!p.warning);
    };
    box.innerHTML = `<h2 class="overview-title">Overview</h2>`
      + section("INVOICE_ICON", "Invoice", rows(o.invoice))
      + section("AMOUNT_ICON", "Amounts", rows(o.amounts))
      + party(o.seller, "SELLER_ICON")
      + party(o.buyer, "BUYER_ICON")
      + section("FORMAT_ICON", "Format and profile", rows(o.format));
  }

  // The XML toolbar: Save, Pretty print, Copy, Find, the text zoom and ⋯ (collapse and expand all).
  const syncSave = () => ($("xmlSave").disabled = $("saveBtn").disabled);
  new MutationObserver(syncSave).observe($("saveBtn"), { attributes: true, attributeFilter: ["disabled"] });
  syncSave();
  $("xmlSave").addEventListener("click", () => save());
  $("xmlCopy").addEventListener("click", () => copyXml());
  $("xmlMoreBtn").addEventListener("click", () => toggleMenu($("xmlMoreBtn"), $("xmlMoreMenu")));
  $("drawerMoreBtn").addEventListener("click", () => toggleMenu($("drawerMoreBtn"), $("drawerMoreMenu")));
  $("renderMoreBtn").addEventListener("click", () => toggleMenu($("renderMoreBtn"), $("renderMoreMenu")));
  $("xmlMoreMenu").addEventListener("click", () => closeMenus());
  const ZOOMS = [0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];
  let xmlZoom = Number(localStorage.getItem("fakt.xmlZoom")) || 1;
  function setXmlZoom(z) {
    xmlZoom = Math.min(Math.max(z, ZOOMS[0]), ZOOMS[ZOOMS.length - 1]);
    localStorage.setItem("fakt.xmlZoom", String(xmlZoom));
    document.documentElement.style.setProperty("--xml-zoom", String(xmlZoom));
    $("xmlZoomLabel").textContent = `${Math.round(xmlZoom * 100)}%`;
    $("xmlZoomOut").disabled = xmlZoom <= ZOOMS[0];
    $("xmlZoomIn").disabled = xmlZoom >= ZOOMS[ZOOMS.length - 1];
  }
  const step = (dir) => {
    const i = ZOOMS.findIndex((z) => z >= xmlZoom - 1e-9);
    setXmlZoom(ZOOMS[Math.min(Math.max(0, (i < 0 ? ZOOMS.length - 1 : i) + dir), ZOOMS.length - 1)]);
  };
  $("xmlZoomOut").addEventListener("click", () => step(-1));
  $("xmlZoomIn").addEventListener("click", () => step(1));
  setXmlZoom(xmlZoom);

  window.faktShell = { paintIcons, renderOverview, refreshValidateLabel, setDrawer, restoreDrawer };
})();
