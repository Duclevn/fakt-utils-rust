// About > About Fakt-utils and Check for updates (Java AboutPage, UpdateNotice).
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  let info = null;

  async function open() {
    showPage("aboutPage", "About is open. Esc closes it.");
    if (!info) {
      info = await invoke("about_info");
      $("aboutVersion").textContent = info.version;
      $("aboutRuntime").textContent = info.runtime;
      $("libNote").textContent = `The libraries bundled in Fakt-utils ${info.version}, from the build's Cargo.lock.`;
      renderLibraries();
      renderChangeLog();
    }
    document.querySelector("#aboutPage [data-close-page]").focus();
  }

  function renderLibraries() {
    const q = $("libFilter").value.toLowerCase().trim();
    const shown = info.libraries.filter((l) => !q || l.toLowerCase().includes(q));
    $("libList").innerHTML = shown.map((l) => `<li>${esc(l)}</li>`).join("");
    $("libCount").textContent = shown.length === info.libraries.length ? `${shown.length} libraries` : `${shown.length} of ${info.libraries.length} libraries`;
  }

  // AboutPage.changeLogContent: each version, newest first, with its changes. English in every language.
  function renderChangeLog() {
    $("changeLogContent").innerHTML = (info.changeLog || [])
      .map((r) => `<h2>${esc(r.version)}</h2>` + r.changes.map((c) => `<div class="change"><div class="change-title">${esc(c.title)}</div><p>${esc(c.description)}</p></div>`).join(""))
      .join("");
  }

  async function checkForUpdates() {
    busy(true);
    status("Checking for updates...");
    try {
      const notice = await invoke("check_for_updates");
      status(`${notice.header}.`);
      busy(false);
      if (notice.page) {
        const go = await dialog.ask(notice.text, { title: "Check for updates", kind: "info", okLabel: notice.button, cancelLabel: "Not now" });
        if (go) await invoke("open_link", { url: notice.page });
      } else {
        await dialog.message(`${notice.header}\n\n${notice.text}`, { title: "Check for updates", kind: "info" });
      }
    } catch (e) {
      status("");
      await dialog.message(String(e), { title: "Check for updates failed", kind: "error" });
    } finally {
      busy(false);
    }
  }

  $("aboutTabs").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-tab]");
    if (!b) return;
    for (const t of document.querySelectorAll("#aboutTabs button")) t.classList.toggle("active", t === b);
    $("aboutContent").hidden = b.dataset.tab !== "about";
    $("changeLogContent").hidden = b.dataset.tab !== "changelog";
    $("librariesContent").hidden = b.dataset.tab !== "libraries";
  });
  $("libFilter").addEventListener("input", renderLibraries);
  $("libCopy").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(info.libraries.join("\n")); } catch (_) { /* nothing to copy into */ }
    $("libCopy").textContent = "Copied";
    setTimeout(() => ($("libCopy").textContent = "Copy list"), 1200);
  });
  // A link opens the browser only when it is clicked, and only an https address.
  document.addEventListener("click", async (e) => {
    const link = e.target.closest("[data-link]");
    if (!link) return;
    try {
      await invoke("open_link", { url: link.dataset.link });
    } catch (err) {
      await dialog.message(String(err), { title: "Open link failed", kind: "error" });
    }
  });

  window.faktAbout = { open, checkForUpdates };
})();
