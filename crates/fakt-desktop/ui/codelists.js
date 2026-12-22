// Tools > Peppol code lists: the Java CodeListsPage over the lists bundled with the app (Rust
// src/code_lists.rs). Search: every word must appear in a column or a detail. Links in the details
// show the linked row in its own list.
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const ALL_STATES = "All states";
  let data = null;
  let list = null;
  const filters = new Map(); // list id -> { search, state, facets: {key: value}, selected, sort }
  let shown = [];

  function current() {
    if (!filters.has(list.id)) filters.set(list.id, { search: "", state: ALL_STATES, facets: {}, selected: null, sort: null });
    return filters.get(list.id);
  }

  function matches(entry, query) {
    if (!query || !query.trim()) return true;
    return query.toLowerCase().trim().split(/\s+/).every((w) => entry.search.includes(w));
  }

  function facetLabel(facet, value) {
    const v = facet.values.find((x) => x.value === value);
    return v ? v.label : value;
  }

  function selectList(id) {
    list = data.lists.find((l) => l.id === id) || data.lists[0];
    for (const b of document.querySelectorAll("#clTabs button")) b.classList.toggle("active", b.dataset.list === list.id);
    const f = current();
    $("clSearch").value = f.search;
    $("clSearch").placeholder = `Search ${list.title}…`; // search.format, the list's own title (CodeListsPage)
    $("clSearch").setAttribute("aria-label", `Search ${list.title}`);
    $("clDescription").textContent = list.description;
    const states = [ALL_STATES, "Active", "Deprecated", "Removed"];
    $("clFacets").innerHTML =
      `<select data-facet="state" aria-label="State">${states.map((s) => `<option${s === f.state ? " selected" : ""}>${esc(s)}</option>`).join("")}</select>` +
      list.facets.map((facet) => `<select data-facet="${esc(facet.key)}" aria-label="${esc(facet.label)}" title="${esc(facet.label)}">
          <option value="">${esc(facet.all)}</option>
          ${facet.values.map((v) => `<option value="${esc(v.value)}"${f.facets[facet.key] === v.value ? " selected" : ""} data-no-i18n>${esc(v.label)}</option>`).join("")}
        </select>`).join("");
    $("clHead").innerHTML = `<tr>${list.columns.map((c) => `<th data-sort="${esc(c.key)}" style="width:${c.width}px">${esc(c.header)}${f.sort && f.sort.key === c.key ? (f.sort.desc ? " ▾" : " ▴") : ""}</th>`).join("")}</tr>`;
    refilter();
  }

  function refilter() {
    const f = current();
    shown = list.entries.filter((e) => {
      if (f.state !== ALL_STATES && e.state !== f.state) return false;
      for (const [key, value] of Object.entries(f.facets)) if (value && e.cells[key] !== value) return false;
      return matches(e, f.search);
    });
    if (f.sort) {
      const k = f.sort.key;
      // Clicking a header sorts the shown rows; otherwise the lists' own order stays.
      shown = shown.slice().sort((a, b) => (a.cells[k] || "").localeCompare(b.cells[k] || "", undefined, { numeric: true }) * (f.sort.desc ? -1 : 1));
    }
    const total = list.entries.length;
    $("clCount").textContent = shown.length === total ? `${total} rows` : `${shown.length} of ${total} rows`;
    const filtering = !!f.search.trim() || f.state !== ALL_STATES || Object.values(f.facets).some(Boolean);
    $("clClear").hidden = !filtering;
    for (const sel of document.querySelectorAll("#clFacets select")) sel.classList.toggle("filtering", sel.selectedIndex > 0);
    // Only the first rows are drawn at once; a search narrows the rest.
    const rows = shown.slice(0, 400);
    $("clRows").innerHTML = rows
      .map((e, i) => `<tr data-row="${i}" tabindex="-1" data-no-i18n>${list.columns
        .map((c, n) => {
          const v = e.cells[c.key] || "";
          // A deprecated or removed code as a small tinted badge; an active one leaves the cell empty.
          if (c.key === "state") return `<td>${v && v !== "Active" ? stateBadge(v) : ""}</td>`;
          return `<td class="${c.monospace ? "mono" : ""}${n === 0 ? " first" : ""}" title="${esc(v)}">${esc(v)}</td>`;
        })
        .join("")}</tr>`)
      .join("");
    $("clNoMatch").hidden = shown.length > 0;
    const keep = f.selected && shown.find((e) => e.code === f.selected);
    select(keep ? shown.indexOf(keep) : shown.length ? 0 : -1, false);
  }

  function select(index, scroll = true) {
    const f = current();
    const entry = shown[index];
    f.selected = entry ? entry.code : null;
    for (const tr of document.querySelectorAll("#clRows tr")) tr.classList.toggle("selected", Number(tr.dataset.row) === index);
    if (scroll) document.querySelector(`#clRows tr[data-row="${index}"]`)?.scrollIntoView({ block: "nearest" });
    showDetails(entry);
  }

  function stateBadge(state) {
    return `<span class="code-lists-state code-lists-state-${esc(state.toLowerCase())}">${esc(state)}</span>`;
  }

  function copyButton(key, description) {
    return `<button type="button" class="code-lists-copy-button" data-copy="${esc(key)}" title="${esc(description)}" aria-label="${esc(description)}">${icon("COPY_ICON", 14, "code-lists-copy-glyph")}</button>`;
  }

  function showDetails(entry) {
    if (!entry) {
      $("clDetails").innerHTML = `<p class="about-text">Select a row to see its details.</p>`;
      return;
    }
    // Each detail: its label above its value; a code value has a Copy on the label line.
    const details = entry.details
      .map((d, i) => {
        if (d.monospace && !d.links.length && d.value === entry.code) return ""; // the well above shows it
        const links = d.links.map((l) => `<button type="button" class="code-lists-link${d.monospace ? " code-lists-mono" : ""}" data-link-list="${esc(l.list)}" data-link-query="${esc(l.query)}" title="Show in ${esc(data.lists.find((x) => x.id === l.list)?.title || "its list")}">${esc(l.text)}</button>`).join("");
        const copy = d.monospace && !d.links.length && d.value ? copyButton(i, `Copy ${d.label}`) : "";
        return `<div class="cl-detail"><div class="code-lists-key-line"><span class="code-lists-key">${esc(d.label)}</span><span class="spacer"></span>${copy}</div>
          ${links ? `<div class="cl-links">${links}</div>` : `<div class="code-lists-value${d.monospace ? " code-lists-mono" : ""}" data-no-i18n>${esc(["Yes", "No", "None"].includes(d.value) && window.t ? window.t(d.value) : d.value)}</div>`}</div>`;
      })
      .join("");
    $("clDetails").innerHTML = `
      <div class="cl-heading"><h2 class="code-lists-detail-title" data-no-i18n>${esc(entry.name)}</h2>
        <div class="cl-state-line">${stateBadge(entry.state)}<span class="about-text">${esc(entry.stateMeaning)}</span></div></div>
      <div class="code-lists-code-well"><span class="code-lists-code code-lists-mono" data-no-i18n>${esc(entry.code)}</span>${copyButton("code", "Copy the code (Ctrl+C in the table)")}</div>
      ${details ? `<div class="cl-fields">${details}</div>` : ""}`;
    $("clDetails").onclick = async (e) => {
      const copy = e.target.closest("[data-copy]");
      if (copy) {
        const text = copy.dataset.copy === "code" ? entry.code : entry.details[Number(copy.dataset.copy)].value;
        try { await navigator.clipboard.writeText(text); } catch (_) { return; }
        // The copy glyph turns into a check for a moment.
        copy.classList.add("code-lists-copied");
        copy.innerHTML = icon("CHECK_ICON", 14, "code-lists-copy-glyph");
        setTimeout(() => { copy.classList.remove("code-lists-copied"); copy.innerHTML = icon("COPY_ICON", 14, "code-lists-copy-glyph"); }, 1500);
        return;
      }
      const link = e.target.closest("[data-link-list]");
      if (link) showOnly(link.dataset.linkList, link.dataset.linkQuery);
    };
  }

  // A link in the details: that list, with no filter but the search for the row, the row selected.
  function showOnly(listId, query) {
    filters.set(listId, { search: query, state: ALL_STATES, facets: {}, selected: query, sort: null });
    selectList(listId);
    document.querySelector("#clRows tr.selected")?.focus();
  }

  $("clSource").addEventListener("click", () => invoke("open_link", { url: "https://docs.peppol.eu/edelivery/codelists/" }));
  $("clSearch").addEventListener("input", () => { current().search = $("clSearch").value; refilter(); });
  $("clSearch").addEventListener("keydown", (e) => {
    if (e.key === "Escape" && $("clSearch").value) {
      e.stopPropagation();
      $("clSearch").value = "";
      current().search = "";
      refilter();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      document.querySelector("#clRows tr.selected")?.focus();
    }
  });
  $("clFacets").addEventListener("change", (e) => {
    const sel = e.target.closest("select");
    if (!sel) return;
    if (sel.dataset.facet === "state") current().state = sel.value;
    else current().facets[sel.dataset.facet] = sel.value;
    refilter();
  });
  $("clClear").addEventListener("click", () => {
    filters.delete(list.id);
    selectList(list.id);
    $("clSearch").focus();
  });
  $("clRows").addEventListener("click", (e) => {
    const tr = e.target.closest("tr[data-row]");
    if (tr) select(Number(tr.dataset.row), false);
  });
  $("clRows").addEventListener("keydown", (e) => {
    const f = current();
    const index = shown.findIndex((x) => x.code === f.selected);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = Math.min(Math.max(0, index + (e.key === "ArrowDown" ? 1 : -1)), Math.min(shown.length, 400) - 1);
      select(next);
      document.querySelector(`#clRows tr[data-row="${next}"]`)?.focus();
    }
  });
  $("clHead").addEventListener("click", (e) => {
    const th = e.target.closest("th[data-sort]");
    if (!th) return;
    const f = current();
    const key = th.dataset.sort;
    f.sort = !f.sort || f.sort.key !== key ? { key, desc: false } : f.sort.desc ? null : { key, desc: true };
    selectList(list.id);
  });
  $("clTabs").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-list]");
    if (b) selectList(b.dataset.list);
  });

  async function open() {
    showPage("codeListsPage", "Peppol code lists are open. Esc closes them.");
    if (!data) {
      try {
        data = await invoke("code_lists");
      } catch (e) {
        $("clDetails").innerHTML = `<p class="problem">The code lists could not be read: ${esc(e)}</p>`;
        return;
      }
      $("clRelease").textContent = `OpenPeppol eDEC Code Lists v${data.version} · released ${data.releaseDate} · bundled with the app`;
      $("clTabs").innerHTML = data.lists
        .map((l) => `<button data-list="${esc(l.id)}" role="tab">${esc(l.title)} (${l.entries.length})</button>`)
        .join("");
      selectList(data.lists[0].id);
    }
    $("clSearch").focus();
  }

  window.faktCodeLists = { open, showOnly };
})();
