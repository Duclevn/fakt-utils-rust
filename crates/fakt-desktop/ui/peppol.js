// Fakt-utils desktop: the Peppol lookup panel (participant lookup and Directory search).
// Every lookup is live: the Rust commands peppol_lookup and directory_search ask the network.
"use strict";

(() => {
  const invoke = window.__TAURI__.core.invoke;
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

  const peppol = {
    invoice: null,        // what peppol_invoice returned for the open invoice
    lookupRun: 0,
    directoryPage: 0,
    directoryRun: 0,
  };

  const STATUS_TEXT = { Registered: "Registered", NotRegistered: "Not registered", LookupFailed: "Lookup failed" };
  const BILLING_TEXT = {
    Supported: "Publishes an active Peppol Billing endpoint",
    NotPublished: "No active Peppol Billing endpoint",
    Unknown: "Billing capability unknown",
  };
  const SUPPORT_TEXT = {
    Supported: "Can receive this invoice's document type",
    NotSupported: "Does not publish this invoice's document type",
    Checking: "Checking",
    Unknown: "Document type support unknown",
  };

  function open(tab) {
    $("peppolPanel").hidden = false;
    document.body.classList.add("peppol-open");
    select(tab || "lookup");
    (tab === "directory" ? $("dirQuery") : $("participantInput")).focus();
  }

  function close() {
    $("peppolPanel").hidden = true;
    document.body.classList.remove("peppol-open");
  }

  function select(tab) {
    for (const b of document.querySelectorAll("#peppolTabs button")) {
      const on = b.dataset.tab === tab;
      b.classList.toggle("active", on);
      b.setAttribute("aria-selected", on ? "true" : "false");
    }
    $("lookupTab").hidden = tab !== "lookup";
    $("directoryTab").hidden = tab !== "directory";
  }

  // ------------------------------------------------------------------ the open invoice's participants

  async function refreshInvoice(path, xml) {
    peppol.invoice = null;
    $("invoiceParticipants").innerHTML = "";
    if (!path) {
      if (typeof setParties === "function") setParties(null);
      return;
    }
    try {
      peppol.invoice = await invoke("peppol_invoice", { path, xml });
    } catch (e) {
      $("invoiceParticipants").innerHTML = `<p class="muted">${esc(e)}</p>`;
      return;
    }
    const inv = peppol.invoice;
    if (typeof setParties === "function") setParties(inv.parties);
    const rows = inv.candidates
      .map((c) => {
        const id = c.participantId || [c.scheme, c.address].filter(Boolean).join(":");
        const action = c.eligible ? `<button class="ghost small" data-participant="${esc(c.participantId)}">Look up</button>` : "";
        return `<li><span class="party">${esc(c.party)}</span><span class="pid">${esc(id || "—")}</span>${action}<span class="muted note">${esc(c.eligible ? c.schemeName : c.message)}</span></li>`;
      })
      .join("");
    $("invoiceParticipants").innerHTML = `
      <h3>This invoice</h3>
      ${inv.documentTypeName ? `<p class="muted">Sent as ${esc(inv.documentTypeName)}</p>` : ""}
      <ul class="participants">${rows}</ul>`;
  }

  // ------------------------------------------------------------------ participant lookup

  async function lookup(participant) {
    participant = (participant ?? $("participantInput").value).trim();
    if (!participant) return;
    $("participantInput").value = participant;
    select("lookup");
    const run = ++peppol.lookupRun;
    $("lookupResults").innerHTML = `<p class="muted">Looking up ${esc(participant)} in Production and Test…</p>`;
    $("lookupBtn").disabled = true;
    try {
      const result = await invoke("peppol_lookup", {
        participant,
        documentType: peppol.invoice?.documentType || null,
        process: peppol.invoice?.process || null,
      });
      if (run !== peppol.lookupRun) return;
      $("lookupResults").innerHTML = result.environments.map(renderEnvironment).join("");
    } catch (e) {
      if (run !== peppol.lookupRun) return;
      $("lookupResults").innerHTML = `<p class="error-text">${esc(e)}</p>`;
    } finally {
      if (run === peppol.lookupRun) $("lookupBtn").disabled = false;
    }
  }

  function row(label, value) {
    return value ? `<dt>${esc(label)}</dt><dd>${esc(value)}</dd>` : "";
  }

  function renderEndpoint(e) {
    return `<dl class="kv">
      ${row("Endpoint URL", e.endpointUrl)}
      ${row("Transport profile", e.transportProfile)}
      ${row("Status", e.status)}
      ${row("Service period", e.servicePeriod)}
      ${row("Service description", e.serviceDescription)}
      ${row("Technical contact", e.technicalContact)}
      ${row("Technical information", e.technicalInformation)}
      ${row("Certificate", e.certificateSubject)}
      ${row("Certificate issuer", e.certificateIssuer)}
      ${row("Valid", e.certificatePeriod)}
    </dl>`;
  }

  function renderDocumentType(d) {
    const processes = d.processes
      .map(
        (p) => `<div class="process"><div class="process-head"><span class="mono">${esc(p.process || "—")}</span><span class="pill ${p.status === "Active" ? "ok" : ""}">${esc(p.status)}</span></div>
          ${p.endpoints.map(renderEndpoint).join("")}</div>`
      )
      .join("");
    const meta = [d.processCountText, d.status].filter(Boolean).join(" · ");
    return `<details class="doctype${d.thisInvoice ? " this-invoice" : ""}" aria-label="${esc(d.accessibleText)}">
      <summary><span class="name">${esc(d.mainName)}</span>${d.nameRemainder ? `<span class="muted"> ${esc(d.nameRemainder)}</span>` : ""}
        ${d.thisInvoice ? `<span class="pill accent">This invoice</span>` : ""}<span class="muted meta">${esc(meta)}</span></summary>
      <dl class="kv">${row("Document scheme", d.scheme)}${row("Document identifier", d.value)}</dl>
      ${d.metadataNote ? `<p class="muted">${esc(d.metadataNote)}</p>` : ""}
      ${processes}
    </details>`;
  }

  function renderEnvironment(r) {
    const state = r.status === "Registered" ? "ok" : r.status === "LookupFailed" ? "error" : "";
    const compat = r.compatibility
      ? `<p class="support"><strong>${esc(SUPPORT_TEXT[r.compatibility.documentTypeStatus] || r.compatibility.documentTypeStatus)}</strong>
         ${r.compatibility.processReason ? `<br><span class="muted">${esc(r.compatibility.processReason)}</span>` : ""}</p>`
      : "";
    const card = r.businessEntities.length
      ? r.businessEntities
          .map(
            (b) => `<dl class="kv">${b.names.map((n) => row(n.language ? `Name (${n.language})` : "Name", n.value)).join("")}${row("Country", b.countryCode)}${row("Registration date", b.registrationDate)}</dl>`
          )
          .join("")
      : `<p class="muted">No Business Card information was returned.</p>`;
    const certs = r.signingCertificates
      .map(
        (c) => `<dl class="kv">${row("Subject", c.subject)}${row("Issuer", c.issuer)}${row("Serial number", c.serialNumber)}${row("Valid", [c.validFrom, c.validUntil].filter(Boolean).join(" – "))}${row("Public key", c.publicKey)}${row("Signature algorithm", c.signatureAlgorithm)}</dl>`
      )
      .join("");
    return `<section class="env-card">
      <header><h3>${esc(r.environment)}</h3><span class="pill ${state}">${esc(STATUS_TEXT[r.status] || r.status)}</span><span class="muted">Checked ${esc(r.checkedAt)}</span></header>
      <p>${esc(BILLING_TEXT[r.billingCapability] || "")}${r.status === "LookupFailed" ? "" : ""}</p>
      <p class="muted">${esc(r.message)}</p>
      ${compat}
      ${r.available ? `<dl class="kv">${row("SML DNS", r.smlDnsZone)}${row("SMP URL", r.smpUrl)}</dl>` : `<p class="muted">No SML/SMP metadata was returned.</p>`}
      ${r.documentTypes.length ? `<h4>Document types</h4>${r.documentTypes.map(renderDocumentType).join("")}` : r.status === "Registered" ? `<p class="muted">No document type details returned.</p>` : ""}
      ${r.status === "Registered" ? `<h4>Business Card</h4>${card}` : ""}
      ${certs ? `<h4>SMP signing certificate <span class="muted">${esc(r.signingCertificateHint)}</span></h4>${certs}` : ""}
    </section>`;
  }

  // ------------------------------------------------------------------ Directory search

  async function search(page = 0) {
    const text = $("dirQuery").value.trim();
    if (!text) return;
    const run = ++peppol.directoryRun;
    peppol.directoryPage = page;
    const environment = document.querySelector("input[name=dirEnv]:checked")?.value || "Production";
    if (page === 0) $("dirResults").innerHTML = `<p class="muted">Searching the ${esc(environment)} Directory…</p>`;
    $("dirMore").hidden = true;
    try {
      const r = await invoke("directory_search", {
        text,
        country: $("dirCountry").value.trim() || null,
        billingOnly: $("dirBilling").checked,
        page,
        environment,
      });
      if (run !== peppol.directoryRun) return;
      if (r.status === "RateLimited") {
        $("dirResults").innerHTML = `<p class="error-text">The Directory asks to wait${r.retryAfterSeconds > 0 ? ` ${r.retryAfterSeconds} seconds` : ""} before the next search.</p>`;
        return;
      }
      if (r.status === "Failed") {
        $("dirResults").innerHTML = `<p class="error-text">${esc(r.message)}</p>`;
        return;
      }
      const items = r.matches
        .map(
          (m) => `<li class="match"><div><strong>${esc(m.name || m.participantId)}</strong> <span class="muted">${esc(m.countryCode)}</span>
            ${m.billingInvoice ? `<span class="pill ok">Billing invoice</span>` : ""}</div>
            <div class="mono muted">${esc(m.participantId)}</div>
            <div class="muted">${m.documentTypeCount === 1 ? "1 document type" : `${m.documentTypeCount} document types`}</div>
            <button class="ghost small" data-participant="${esc(m.participantId)}">Look up</button></li>`
        )
        .join("");
      const head = `<p class="muted">${r.totalCount === 1 ? "1 participant" : `${r.totalCount} participants`} in ${esc(r.environment)}</p>`;
      if (page === 0) $("dirResults").innerHTML = head + `<ol class="matches">${items}</ol>`;
      else $("dirResults").querySelector("ol.matches")?.insertAdjacentHTML("beforeend", items);
      $("dirMore").hidden = !r.hasMore;
    } catch (e) {
      if (run !== peppol.directoryRun) return;
      $("dirResults").innerHTML = `<p class="error-text">${esc(e)}</p>`;
    }
  }

  // ------------------------------------------------------------------ wiring

  document.addEventListener("click", (ev) => {
    const b = ev.target.closest("button[data-participant]");
    if (b && b.closest("#peppolPanel")) {
      lookup(b.dataset.participant.replace(/^iso6523-actorid-upis::/, ""));
    }
  });
  $("peppolBtn").addEventListener("click", () => ($("peppolPanel").hidden ? open("lookup") : close()));
  $("peppolClose").addEventListener("click", close);
  for (const b of document.querySelectorAll("#peppolTabs button")) b.addEventListener("click", () => select(b.dataset.tab));
  $("lookupForm").addEventListener("submit", (ev) => {
    ev.preventDefault();
    lookup();
  });
  $("dirForm").addEventListener("submit", (ev) => {
    ev.preventDefault();
    search(0);
  });
  $("dirMore").addEventListener("click", () => search(peppol.directoryPage + 1));
  document.addEventListener("keydown", (ev) => {
    const mod = ev.ctrlKey || ev.metaKey;
    if (mod && ev.key.toLowerCase() === "l") {
      ev.preventDefault();
      $("peppolPanel").hidden ? open("lookup") : close();
    } else if (ev.key === "Escape" && !$("peppolPanel").hidden) {
      close();
    }
  });

  window.faktPeppol = { refreshInvoice, open, close, lookup };
})();
