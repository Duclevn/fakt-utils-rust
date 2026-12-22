// File > New test invoice (beta): the Java TestInvoicePage. The country sets the two fictional
// companies, the currency, the VAT rates and the formats; the format sets the processes (BT-23).
// Rust (src/test_invoice_view.rs) checks the form and works out the totals on every change. What
// was typed stays while the app runs, so a second variant is a few clicks away.
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const form = {
    country: "FRANCE", format: "", process: "", creditNote: false,
    number: "", issueDate: "", precedingNumber: "TEST-0000", precedingDate: "",
    lines: [], adjustments: [],
  };
  let defaults = null;
  let view = null;
  let started = false;
  let run = 0;

  // Country names in the chosen language, as Java's CountryNames; the other lists are data or translated as texts.
  function countryName(item) {
    const lang = window.faktI18n?.LANG || "en";
    if (lang === "en" || !/^[A-Z]{2}$/.test(item.code || "")) return item.label;
    try { return new Intl.DisplayNames([lang], { type: "region" }).of(item.code) || item.label; } catch { return item.label; }
  }

  function options(select, items, value) {
    const country = select.id === "tiCountry";
    const html = items.map((i) => `<option value="${esc(i.id)}">${esc(country ? countryName(i) : i.label)}</option>`).join("");
    if (select.dataset.html !== html) {
      select.innerHTML = html;
      select.dataset.html = html;
    }
    select.value = value;
  }

  function rateOptions(rates, value) {
    return rates.map((r) => `<option value="${esc(r)}"${r === value ? " selected" : ""}>${esc(r)} %</option>`).join("");
  }

  async function loadCountry(id) {
    const was = defaults;
    defaults = await invoke("test_invoice_defaults", { country: id });
    form.country = defaults.country;
    if (!started) {
      form.number = defaults.number;
      form.issueDate = defaults.issueDate;
      form.precedingDate = defaults.precedingDate;
      started = true;
    }
    const samples = defaults.sampleLines;
    if (form.lines.length === 0) form.lines = samples.map((l) => ({ ...l }));
    // The standard rate stays the standard rate, zero stays zero, any other becomes the sample's lower rate.
    const translate = (rate) => {
      if (!was || rate == null) return rate;
      if (rate === was.vatRates[0]) return defaults.vatRates[0];
      if (Number(rate) === 0) return defaults.vatRates[defaults.vatRates.length - 1];
      return samples[samples.length - 1].rate;
    };
    for (const line of form.lines) line.rate = translate(line.rate);
    for (const a of form.adjustments) a.rate = translate(a.rate);
    options($("tiCountry"), defaults.countries, form.country);
    $("tiNote").textContent = defaults.note;
    $("tiNote").hidden = !defaults.note;
    $("tiParties").innerHTML = defaults.parties
      .map((p) => `<h2>${esc(p.title)}</h2><dl class="ti-facts">${p.facts.map(([k, v]) => `<dt>${esc(k)}</dt><dd data-no-i18n>${esc(v)}</dd>`).join("")}</dl>`)
      .join("");
    form.format = "";
    renderRows();
    await refresh();
  }

  function renderRows() {
    const rates = defaults.vatRates;
    const lines = form.lines.map((l, i) => `
      <div class="ti-row" data-line="${i}">
        <input data-f="description" value="${esc(l.description)}" aria-label="Line ${i + 1} description" class="desc">
        <input data-f="quantity" value="${esc(l.quantity)}" aria-label="Line ${i + 1} quantity" class="num">
        <input data-f="price" value="${esc(l.price)}" aria-label="Line ${i + 1} net price" class="num">
        <select data-f="rate" aria-label="Line ${i + 1} VAT rate">${rateOptions(rates, l.rate)}</select>
        <span class="amount" data-amount></span>
        <button class="ghost small" data-remove title="Remove Line ${i + 1}" aria-label="Remove Line ${i + 1}"${form.lines.length === 1 ? " disabled" : ""}>${icon("CLOSE_ICON", 14)}</button>
      </div>`).join("");
    const adjustments = form.adjustments.map((a, i) => {
      const name = `${a.charge ? "Freight charge" : "Discount"} ${i + 1}`;
      const targets = [`<option value="-1"${a.target === -1 ? " selected" : ""}>on the whole invoice</option>`]
        .concat(form.lines.map((_, n) => `<option value="${n}"${a.target === n ? " selected" : ""}>on line ${n + 1}</option>`))
        .join("");
      const rate = a.target >= 0 ? form.lines[a.target].rate : a.rate;
      return `
      <div class="ti-row adj" data-adj="${i}">
        <span class="kind">${a.charge ? "Freight charge" : "Discount"}</span>
        <select data-f="target" aria-label="${name} applies to">${targets}</select>
        <input data-f="amount" value="${esc(a.amount)}" aria-label="${name} amount" class="num">
        <select data-f="rate" aria-label="${name} VAT rate"${a.target >= 0 ? " disabled" : ""}>${rateOptions(rates, rate)}</select>
        <span class="amount" data-amount></span>
        <button class="ghost small" data-remove title="Remove ${name}" aria-label="Remove ${name}">${icon("CLOSE_ICON", 14)}</button>
      </div>`;
    }).join("");
    const price = `Net price (${defaults.currency})`;
    $("tiLines").innerHTML = `<div class="ti-row head"><span>Description</span><span>Quantity</span><span>${esc(price)}</span><span>VAT</span><span class="amount">Amount</span><span></span></div>${lines}${adjustments}`;
  }

  async function refresh() {
    const mine = ++run;
    const v = await invoke("test_invoice_view", { form });
    if (mine !== run) return;
    view = v;
    form.format = v.format;
    form.process = v.process;
    options($("tiFormat"), v.formats, v.format);
    options($("tiProcess"), v.processes, v.process);
    $("tiProcess").disabled = v.processLocked;
    $("tiNumber").value !== form.number && ($("tiNumber").value = form.number);
    $("tiIssueDate").value !== form.issueDate && ($("tiIssueDate").value = form.issueDate);
    $("tiPreceding").value !== form.precedingNumber && ($("tiPreceding").value = form.precedingNumber);
    $("tiPrecedingDate").value !== form.precedingDate && ($("tiPrecedingDate").value = form.precedingDate);
    document.querySelectorAll(".ti-preceding").forEach((el) => el.classList.toggle("off", !form.creditNote));
    mark($("tiNumber"), v.invalid.number);
    mark($("tiIssueDate"), v.invalid.issueDate);
    mark($("tiPreceding"), v.invalid.precedingNumber);
    mark($("tiPrecedingDate"), v.invalid.precedingDate);
    $("tiNumberHint").textContent = v.numberHint;
    $("tiNumberHint").hidden = !v.numberHint;
    $("tiDateHint").textContent = v.dateHint;
    $("tiDateHint").className = v.invalid.issueDate ? "problem" : "muted";
    document.querySelectorAll("#tiLines [data-line]").forEach((row) => {
      const i = Number(row.dataset.line);
      const bad = v.invalid.lines[i] || {};
      for (const f of ["description", "quantity", "price"]) mark(row.querySelector(`[data-f="${f}"]`), bad[f]);
      row.querySelector("[data-amount]").textContent = v.lineAmounts[i] ?? "";
    });
    document.querySelectorAll("#tiLines [data-adj]").forEach((row) => {
      const i = Number(row.dataset.adj);
      mark(row.querySelector('[data-f="amount"]'), v.invalid.adjustments[i]);
      row.querySelector("[data-amount]").textContent = v.adjustmentAmounts[i] ?? "";
    });
    $("tiTotals").innerHTML = v.totals.length
      ? v.totals.map((r) => `<dt>${esc(r.name)}</dt><dd class="${r.sum ? "sum" : ""}" data-no-i18n>${esc(r.value)}</dd>`).join("")
      : `<dt>Net</dt><dd>—</dd><dt>Total</dt><dd class="sum">—</dd>`;
    $("tiProblem").textContent = v.message || "";
    $("tiProblem").hidden = !v.message;
    $("tiGoToField").hidden = !v.goToField;
    $("tiCreate").disabled = !v.canCreate;
    $("tiAddLine").disabled = form.lines.length >= v.maxLines;
    $("tiAddDiscount").disabled = $("tiAddCharge").disabled = form.adjustments.length >= v.maxAdjustments;
  }

  function mark(el, bad) {
    if (el) el.classList.toggle("invalid", !!bad);
  }

  function addLine() {
    const rates = defaults.vatRates;
    const rate = rates.find((r) => form.lines.every((l) => l.rate !== r)) || rates[0];
    form.lines.push({ description: `Item ${form.lines.length + 1}`, quantity: "1", price: "100.00", rate });
    renderRows();
    refresh();
    document.querySelector(`#tiLines [data-line="${form.lines.length - 1}"] [data-f="description"]`)?.focus();
  }

  function addAdjustment(charge) {
    form.adjustments.push({ charge, target: -1, amount: charge ? "15.00" : "50.00", rate: form.lines[0].rate });
    renderRows();
    refresh();
    const input = document.querySelector(`#tiLines [data-adj="${form.adjustments.length - 1}"] [data-f="amount"]`);
    if (input) { input.focus(); input.select(); }
  }

  $("tiLines").addEventListener("input", (e) => {
    const row = e.target.closest("[data-line],[data-adj]");
    const f = e.target.dataset.f;
    if (!row || !f) return;
    if (row.dataset.line !== undefined) {
      form.lines[Number(row.dataset.line)][f] = e.target.value;
      // An adjustment on this line shows the line's rate.
      if (f === "rate") renderRowsKeepingFocus();
    } else {
      const a = form.adjustments[Number(row.dataset.adj)];
      if (f === "target") {
        a.target = Number(e.target.value);
        renderRowsKeepingFocus();
      } else {
        a[f] = e.target.value;
      }
    }
    refresh();
  });

  function renderRowsKeepingFocus() {
    const active = document.activeElement;
    const row = active && active.closest("[data-line],[data-adj]");
    const key = row ? (row.dataset.line !== undefined ? `[data-line="${row.dataset.line}"]` : `[data-adj="${row.dataset.adj}"]`) : null;
    const f = active && active.dataset.f;
    renderRows();
    if (key && f) document.querySelector(`#tiLines ${key} [data-f="${f}"]`)?.focus();
  }

  $("tiLines").addEventListener("click", (e) => {
    const remove = e.target.closest("[data-remove]");
    if (!remove) return;
    const row = remove.closest("[data-line],[data-adj]");
    if (row.dataset.line !== undefined) {
      const index = Number(row.dataset.line);
      if (form.lines.length === 1) return;
      form.lines.splice(index, 1);
      form.adjustments = form.adjustments
        .filter((a) => a.target !== index)
        .map((a) => ({ ...a, target: a.target > index ? a.target - 1 : a.target }));
      renderRows();
      document.querySelector(`#tiLines [data-line="${Math.min(index, form.lines.length - 1)}"] [data-f="description"]`)?.focus();
    } else {
      const index = Number(row.dataset.adj);
      form.adjustments.splice(index, 1);
      renderRows();
    }
    refresh();
  });

  $("tiCountry").addEventListener("change", () => loadCountry($("tiCountry").value));
  $("tiFormat").addEventListener("change", () => { form.format = $("tiFormat").value; refresh(); });
  $("tiProcess").addEventListener("change", () => { form.process = $("tiProcess").value; refresh(); });
  for (const r of document.querySelectorAll('input[name="tiType"]')) {
    r.addEventListener("change", () => { form.creditNote = r.value === "credit" && r.checked; refresh(); });
  }
  const fields = { tiNumber: "number", tiIssueDate: "issueDate", tiPreceding: "precedingNumber", tiPrecedingDate: "precedingDate" };
  for (const [id, key] of Object.entries(fields)) {
    $(id).addEventListener("input", () => { form[key] = $(id).value; refresh(); });
  }
  $("tiAddLine").addEventListener("click", addLine);
  $("tiAddDiscount").addEventListener("click", () => addAdjustment(false));
  $("tiAddCharge").addEventListener("click", () => addAdjustment(true));
  $("tiGoToField").addEventListener("click", () => {
    const bad = [...document.querySelectorAll("#testInvoicePage .invalid")].find((el) => el.offsetParent !== null);
    if (bad) bad.focus();
  });

  $("tiCreate").addEventListener("click", async () => {
    if (!view || !view.canCreate) return;
    const folder = state.doc ? folderOf(state.doc.source) : null;
    const path = await dialog.save({
      title: "Save test invoice",
      defaultPath: folder ? joinPath(folder, view.defaultName) : view.defaultName,
      filters: [{ name: view.filterName, extensions: [view.extension.slice(1)] }],
    });
    if (!path) return;
    busy(true);
    status("Creating the test invoice...");
    try {
      const made = await invoke("create_test_invoice", { form, target: path, openFiles: openFiles() });
      const fresh = await invoke("test_invoice_defaults", { country: form.country });
      form.number = fresh.number;
      refresh();
      status("");
      toast(made.announce);
      // The file is written before any question about the open invoice's unsaved changes.
      if (await confirmDiscard()) {
        closePage();
        state.profile = made.profile;
        $("profileSelect").value = made.profile;
        await openPath(made.path);
      }
    } catch (e) {
      status("");
      await dialog.message(String(e), { title: "New test invoice failed", kind: "error" });
    } finally {
      busy(false);
    }
  });

  async function open() {
    showPage("testInvoicePage", "New test invoice is open. Esc closes it.");
    if (!defaults) await loadCountry(form.country);
    else refresh();
    $("tiCountry").focus();
  }

  window.faktTestInvoice = { open };
})();
