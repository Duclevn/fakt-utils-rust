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
      $("libNote").textContent = `The libraries bundled in Fakt-utils ${info.version}, listed when this version was built.`;
      renderLibraries();
      renderChangeLog();
    }
    document.querySelector("#aboutPage [data-close-page]").focus();
  }

  function renderLibraries() {
    const q = $("libFilter").value.toLowerCase().trim();
    const shown = info.libraries.filter((l) => !q || l.toLowerCase().includes(q));
    $("libList").innerHTML = shown.map((l) => {
      const [name, version = ""] = l.split(" ");
      return `<li class="about-dependency-row" data-no-i18n><span class="about-dependency-name">${esc(name)}</span><span class="spacer"></span><span class="about-dependency-version">${esc(version)}</span></li>`;
    }).join("");
    $("libCount").textContent = shown.length === info.libraries.length ? `${shown.length} libraries` : `${shown.length} of ${info.libraries.length} libraries`;
  }

  // AboutPage.changeLogContent: each version, newest first, with its changes. English in every language.
  function renderChangeLog() {
    $("changeLogContent").innerHTML = (info.changeLog || [])
      .map((r) => `<div class="about-release" data-no-i18n><div class="about-section-title">${esc(r.version)}</div>` + r.changes.map((c) => `<div class="change"><div class="about-change-title">${esc(c.title)}</div><div class="about-text">${esc(c.description)}</div></div>`).join("") + `</div>`)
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
    $("changeLogContent").hidden = b.dataset.tab !== "changelog";
    $("librariesContent").hidden = b.dataset.tab !== "libraries";
  });
  $("libFilter").addEventListener("input", renderLibraries);
  $("libCopy").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(info.libraries.join("\n")); } catch (_) { /* nothing to copy into */ }
    $("libCopy").lastElementChild.textContent = "Copied";
    setTimeout(() => ($("libCopy").lastElementChild.textContent = "Copy list"), 1500);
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
