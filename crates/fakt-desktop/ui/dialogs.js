// The app's own question and warning dialogs, as the Java app's themed alerts (DesktopDialogs).
"use strict";

(() => {
  const tr = (x) => (window.faktI18n ? window.faktI18n.t(x) : x);

  // A text with {0}, {1}… in this language: the sentence is translated first, its arguments go in after.
  function fill(template, ...args) {
    const mark = (i) => `\u2063${i}\u2063`;
    let out = tr(template.replace(/\{(\d)\}/g, (_, i) => mark(i)));
    args.forEach((a, i) => (out = out.split(mark(i)).join(String(a))));
    return out;
  }

  const count = (n, word) => tr(`${n} ${word}${n === 1 ? "" : "s"}`);
  const errorsOf = (report) => (report.fatalCount || 0) + (report.errorCount || 0);

  // ValidationUiPresentation.summary: "2 errors, 1 warning".
  const summary = (report) => `${count(errorsOf(report), "error")}, ${count(report.warningCount || 0, "warning")}`;

  // ---------------------------------------------------------------------------------------------
  // Dialogs

  let current = null;

  /**
   * Asks with the buttons given ({id, label, style: "primary" | "risky", default}); resolves to the
   * pressed button's id, or null for Esc and the close button. Body texts are already translated.
   */
  function ask({ title, header, body = [], details = "", kind = "question", buttons }) {
    if (current) current(null);
    return new Promise((resolve) => {
      const layer = document.createElement("div");
      layer.className = "app-dialog-layer";
      const box = document.createElement("div");
      box.className = `app-dialog app-dialog-${kind}`;
      box.setAttribute("role", "alertdialog");
      box.setAttribute("aria-modal", "true");
      box.setAttribute("aria-label", tr(title));
      const el = (tag, cls, text) => {
        const node = document.createElement(tag);
        if (cls) node.className = cls;
        if (text !== undefined) node.textContent = text;
        return node;
      };
      const bar = el("div", "app-dialog-title", tr(title));
      const head = el("div", "app-dialog-header");
      const glyph = kind === "question" ? "INFO_ICON" : kind === "error" ? "ERROR_ICON" : "WARNING_ICON";
      head.innerHTML = icon(glyph, 22, `app-dialog-glyph`);
      head.append(el("span", "", tr(header)));
      const content = el("div", "app-dialog-body");
      for (const text of body.filter(Boolean)) content.append(el("p", "", text));
      box.append(bar, head, content);
      if (details) {
        const more = el("details", "app-dialog-details");
        more.append(el("summary", "", tr("Technical details")), el("pre", "", details));
        box.append(more);
      }
      const row = el("div", "app-dialog-buttons");
      const before = document.activeElement;
      const done = (id) => {
        current = null;
        layer.remove();
        document.removeEventListener("keydown", keys, true);
        if (before && before.focus && document.contains(before)) before.focus({ preventScroll: true });
        resolve(id);
      };
      current = done;
      let preferred = null;
      for (const b of buttons) {
        const button = el("button", `app-dialog-button ${b.style || ""}`, tr(b.label));
        button.type = "button";
        button.addEventListener("click", () => done(b.id ?? null));
        row.append(button);
        if (b.default) preferred = button;
      }
      box.append(row);
      // The dialog's texts are translated here, so the page's translator leaves them alone.
      box.setAttribute("data-no-i18n", "");
      layer.append(box);
      // While the dialog is open the keys are its own: Esc cancels, Tab stays inside.
      const keys = (e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          done(null);
        } else if (e.key === "Tab") {
          const focusable = [...box.querySelectorAll("button, summary")];
          const i = focusable.indexOf(document.activeElement);
          e.preventDefault();
          e.stopPropagation();
          focusable[(i + (e.shiftKey ? focusable.length - 1 : 1)) % focusable.length].focus();
        } else if (e.ctrlKey || e.metaKey || e.altKey || /^F\d+$/.test(e.key)) {
          e.preventDefault();
          e.stopPropagation();
        } else {
          e.stopPropagation();
        }
      };
      document.addEventListener("keydown", keys, true);
      document.body.append(layer);
      (preferred || row.querySelector("button")).focus();
    });
  }

  // ---------------------------------------------------------------------------------------------
  // Work that must not be interrupted: an unseen layer takes the pointer, and the keys stop here.

  let blocker = null;
  const swallow = (e) => {
    e.preventDefault();
    e.stopImmediatePropagation();
  };

  function block(on) {
    if (on && !blocker) {
      blocker = document.createElement("div");
      blocker.className = "app-busy-layer";
      document.body.append(blocker);
      window.addEventListener("keydown", swallow, true);
    } else if (!on && blocker) {
      blocker.remove();
      blocker = null;
      window.removeEventListener("keydown", swallow, true);
    }
  }

  window.faktDialog = { ask, block, fill, count, summary, errorsOf };
})();
