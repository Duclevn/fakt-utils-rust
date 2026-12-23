// The finding card (FindingCard.java and FindingCardOverlay.java): the selected finding under its
// line in the XML editor, with the line banded and the faulty text dotted; a finding with no place in
// the XML opens under its row of the table instead.
"use strict";

(() => {
  const tr = (x) => (window.faktI18n ? window.faktI18n.t(x) : x);
  const $ = (id) => document.getElementById(id);
  const el = (tag, cls, text) => {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text !== undefined && text !== null) node.textContent = text;
    return node;
  };

  let shown = null; // {index, from, markFrom, markTo, line, card, layer}
  let technicalOpen = false;

  const zoom = () => Number(document.documentElement.style.zoom) || 1;
  const isError = (issue) => issue.blocking || issue.severity === "ERROR" || issue.severity === "FATAL";
  const severityLabel = (issue) => tr(isError(issue) ? "Error" : issue.severity === "WARNING" ? "Warning" : "Info");

  const ENGINES = {
    INPUT: "Input checks", DDD: "Profile detection (DDD)", PHIVE: "Invoice rules (phive)",
    KALTBLUT: "Factur-X container (Kaltblut)", XML: "XML structure", SAVE: "Save operation",
  };
  const engine = (issue) => (ENGINES[issue.layer] ? tr(ENGINES[issue.layer]) : issue.layer === "MUSTANG" ? "Factur-X (Mustang)" : issue.validationLib);
  const roleText = (issue) => {
    const role = (issue.role || "").trim();
    const known = { ERROR: "Error", WARNING: "Warning", WARN: "Warning", INFO: "Information", INFORMATION: "Information" }[role.toUpperCase()];
    return known ? tr(known) : role;
  };

  function iconButton(name, size, title, run) {
    const b = el("button", "quiet-button icon finding-nav");
    b.type = "button";
    b.title = tr(title);
    b.setAttribute("aria-label", tr(title));
    b.innerHTML = icon(name, size);
    b.addEventListener("click", run);
    return b;
  }

  // "Technical details": one summary line with Copy, or the grid.
  function technical(issue, copy, relayout) {
    const box = el("div", "finding-tech");
    const line = el("div", "finding-tech-line");
    const toggle = el("button", "finding-tech-toggle");
    toggle.type = "button";
    const sum = el("span", "finding-tech-summary", [issue.artefact, engine(issue), roleText(issue)].filter((p) => p && p.trim()).join(" · "));
    const copyButton = el("button", "finding-tech-toggle finding-copy");
    copyButton.type = "button";
    copyButton.innerHTML = icon("COPY_ICON", 14);
    copyButton.append(el("span", "", tr("Copy")));
    copyButton.title = tr("Copy this finding with its technical context");
    copyButton.addEventListener("click", copy);
    line.append(toggle, sum, el("span", "spacer"), copyButton);
    const grid = el("dl", "finding-tech-grid");
    const rows = [
      ["Validator test", (issue.test || "").trim().toLowerCase() === "false" ? "" : issue.test, true],
      ["Layer / engine", engine(issue)],
      ["Rule artefact", issue.artefact],
      ["Context", issue.displayLocation],
      ["Source document", issue.sourceLocation],
      ["Validator flag / role", roleText(issue)],
    ];
    for (const [name, value, long] of rows) {
      if (!value || !String(value).trim()) continue;
      const dd = el("dd");
      const text = el("span", long ? "finding-clamp" : "", String(value).trim());
      dd.append(text);
      if (long && String(value).length > 180) {
        const more = el("button", "finding-tech-toggle", tr("Show all"));
        more.type = "button";
        more.addEventListener("click", () => {
          const all = text.classList.toggle("open");
          more.textContent = tr(all ? "Show less" : "Show all");
          relayout();
        });
        dd.append(more);
      }
      grid.append(el("dt", "", tr(name)), dd);
    }
    const apply = () => {
      toggle.innerHTML = icon(technicalOpen ? "DOWN_ICON" : "NEXT_ICON", 14);
      toggle.append(el("span", "", tr("Technical details")));
      toggle.setAttribute("aria-expanded", String(technicalOpen));
      grid.hidden = !technicalOpen;
      sum.hidden = technicalOpen;
    };
    toggle.addEventListener("click", () => {
      technicalOpen = !technicalOpen;
      apply();
      relayout();
    });
    apply();
    box.append(line, grid);
    return box;
  }

  function message(issue) {
    return el("div", "finding-message", cleanMessage(issue));
  }

  function base(issue) {
    const card = el("div", `finding-card ${isError(issue) ? "finding-card-error" : "finding-card-warning"}`);
    card.setAttribute("data-no-i18n", "");
    return card;
  }

  const copyOf = (issue) => () => {
    const text = state.stale ? `Out of date: the XML changed since validation.\n${issue.copyText}` : issue.copyText;
    copyText(text, faktDialog.fill("Copied the {0} finding to the clipboard.", issue.code));
  };

  function xmlCard(issue, index) {
    const rows = shownFindings();
    const position = rows.indexOf(index) + 1;
    const card = base(issue);
    const header = el("div", "finding-header");
    header.innerHTML = icon(isError(issue) ? "ERROR_ICON" : "WARNING_ICON", 16, isError(issue) ? "sev-error" : "sev-warning");
    const subtitle = `${severityLabel(issue)} · ${tr(issue.set)}`;
    header.append(
      el("span", "finding-code", issue.code),
      el("span", "finding-set", state.stale ? faktDialog.fill("{0} · out of date, the element may have moved", subtitle) : subtitle),
      el("span", "spacer"),
      iconButton("UP_ICON", 14, "Previous finding (Shift+F8)", () => stepFinding(-1)),
      el("span", "finding-position", `${position} / ${rows.length}`),
      iconButton("DOWN_ICON", 14, "Next finding (F8)", () => stepFinding(1)),
      iconButton("CLOSE_ICON", 14, "Close (Esc)", () => hide(true)),
    );
    card.append(header, message(issue));

    const line = el("div", "finding-element");
    line.append(el("span", "finding-label", tr("Element")));
    const named = termOfText(issue.code, issue.message);
    const target = findingTarget(issue);
    const term = (named && termName(named)) || (target ? target.term : "");
    if (term) line.append(el("span", "finding-term", term));
    if (target) {
      const steps = [...target.crumbs, ...(target.attribute ? [`@${target.attribute}`] : [])];
      const crumb = el("span", "finding-crumb", steps.join(" › "));
      crumb.title = issue.displayLocation;
      line.append(crumb);
    } else if (!term) line.append(el("span", "finding-label", tr("No element reported")));
    card.append(line);
    if ((issue.guidance || "").trim()) {
      const g = el("div", "finding-element");
      g.append(el("span", "finding-label", tr("Expected / allowed values")), el("span", "finding-guidance", issue.guidance.trim()));
      card.append(g);
    }
    card.append(technical(issue, copyOf(issue), () => place()));
    return card;
  }

  function rowCard(issue) {
    const card = base(issue);
    card.classList.add("finding-card-row");
    card.append(message(issue));
    let reason;
    if (issue.set === "Factur-X PDF container") reason = tr("this finding is about the PDF.");
    else if (!issue.location || issue.location.trim() !== issue.displayLocation) reason = tr("the validator reported no element for this finding.");
    else if (isXPath(issue.location)) reason = tr("the element was not found in the validated XML.");
    else reason = faktDialog.fill("the validator reported “{0}”, which is not an XML element.", issue.displayLocation);
    card.append(el("div", "finding-note", faktDialog.fill("No place in the XML: {0}", reason)));
    card.append(technical(issue, copyOf(issue), () => {}));
    return card;
  }

  // The offsets the finding marks in the editor's text: the faulty attribute, else the element's start tag.
  function marked(issue, line, column) {
    const doc = xmlEditor.view.state.doc;
    const l = doc.line(Math.max(1, Math.min(line, doc.lines)));
    const start = Math.min(l.from + column - 1, l.to);
    const head = doc.sliceString(start, Math.min(doc.length, start + 4000));
    const tag = /^<(?:"[^"]*"|'[^']*'|[^'">])*>?/.exec(head);
    const open = tag ? tag[0] : "";
    const attribute = findingTarget(issue)?.attribute;
    if (attribute) {
      const escaped = attribute.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const m = new RegExp(`\\s((?:[\\w.-]+:)?${escaped}\\s*=\\s*(?:"[^"]*"|'[^']*'))`).exec(open);
      if (m) {
        const from = start + m.index + 1;
        return { caret: from, from, to: from + m[1].length };
      }
    }
    // Only the first line of a start tag that runs over several.
    const first = open.split("\n")[0];
    return { caret: start, from: start, to: start + first.length };
  }

  /** Shows the finding `index` of the report: under its XML line, or under its row. */
  function show(index) {
    hide(false);
    const issue = state.report?.issues[index];
    if (!issue) return;
    const line = state.lines[index];
    if (!line) {
      const row = rowOf(index);
      if (!row) return;
      const item = el("li", "finding-row-card");
      item.append(rowCard(issue));
      row.after(item);
      item.scrollIntoView({ block: "nearest" });
      // The keys follow, so that Ctrl+C copies this finding and not the one before.
      if (document.activeElement?.closest("#findings")) rowOf(index)?.focus({ preventScroll: true });
      shown = { index, row: item };
      return;
    }
    const editorWasFocused = !!document.activeElement?.closest("#editorView");
    goToLine(line[0], line[1]);
    const mark = marked(issue, line[0], line[1]);
    xmlEditor.view.dispatch({ selection: { anchor: mark.caret } });
    updateCursor();
    // Stepping from the table leaves the keys with the table, as in the Java app.
    if (!editorWasFocused) rowOf(index)?.focus({ preventScroll: true });
    const layer = el("div", "finding-layer");
    layer.id = "findingLayer";
    const band = el("div", `finding-band${isError(issue) ? "" : " warning"}`);
    const dots = el("div", `finding-dots${isError(issue) ? "" : " warning"}`);
    const notch = el("div", "finding-notch");
    const card = xmlCard(issue, index);
    layer.append(band, dots, notch, card);
    $("editorView").parentElement.append(layer);
    const from = xmlEditor.view.state.doc.lineAt(mark.caret).number;
    shown = { index, line: from, mark, layer, band, dots, notch, card, text: xmlEditor.value.slice(0, xmlEditor.view.state.doc.line(from).to) };
    place();
    // The editor scrolls after this turn; place again once it has.
    requestAnimationFrame(place);
    setTimeout(place, 60);
    const where = faktDialog.fill("Line {0}, column {1}", line[0], mark.caret - xmlEditor.view.state.doc.line(from).from + 1);
    status(`${issue.code}: ${where}.`);
  }

  function place() {
    if (!shown?.layer) return;
    const view = xmlEditor.view;
    const host = shown.layer.parentElement;
    const editor = $("editorView");
    const scale = zoom();
    // The layer covers the editor only.
    shown.layer.style.top = `${editor.offsetTop}px`;
    shown.layer.style.left = `${editor.offsetLeft}px`;
    shown.layer.style.width = `${editor.offsetWidth}px`;
    shown.layer.style.height = `${editor.offsetHeight}px`;
    if (!host || editor.hidden) return;
    const box = shown.layer.getBoundingClientRect();
    const block = view.lineBlockAt(Math.min(shown.mark.caret, view.state.doc.length));
    const top = (view.documentTop - box.top) / scale + block.top;
    const height = block.height;
    Object.assign(shown.band.style, { top: `${top}px`, height: `${height}px` });
    const a = view.coordsAtPos(shown.mark.from, 1);
    const b = view.coordsAtPos(Math.min(shown.mark.to, view.state.doc.length), -1);
    const gutter = view.scrollDOM.querySelector(".cm-gutters")?.getBoundingClientRect();
    const textLeft = gutter ? (gutter.right - box.left) / scale : 48;
    let markLeft = textLeft + 12;
    if (a && b) {
      markLeft = (a.left - box.left) / scale;
      const width = Math.max(8, (b.right - a.left) / scale);
      Object.assign(shown.dots.style, { display: "block", top: `${top + height - 3}px`, left: `${markLeft}px`, width: `${width}px` });
    } else shown.dots.style.display = "none";
    const available = editor.offsetWidth - 24;
    const width = Math.min(700, available);
    const left = Math.max(8, Math.min(textLeft + 4, editor.offsetWidth - width - 16));
    Object.assign(shown.card.style, { top: `${top + height + 8}px`, left: `${left}px`, width: `${width}px` });
    const notchLeft = Math.max(left + 14, Math.min(markLeft + 16, left + width - 26));
    Object.assign(shown.notch.style, { top: `${top + height + 2}px`, left: `${notchLeft}px` });
    // A card that would end below the editor scrolls inside itself.
    shown.card.style.maxHeight = `${Math.max(120, editor.offsetHeight - (top + height + 8) - 6)}px`;
    const visible = top + height > 0 && top < editor.offsetHeight;
    shown.layer.style.visibility = visible ? "" : "hidden";
  }

  /** Takes the card away; `refocus` gives the keys back to the finding's row. */
  function hide(refocus) {
    if (!shown) return;
    const index = shown.index;
    shown.layer?.remove();
    shown.row?.remove();
    shown = null;
    if (refocus) rowOf(index)?.focus({ preventScroll: true });
  }

  // An edit at or above the card's line moves the line: the card closes.
  function edited() {
    if (shown?.layer && xmlEditor.value.slice(0, shown.text.length) !== shown.text) hide(false);
  }

  function attach() {
    xmlEditor.view.scrollDOM.addEventListener("scroll", place);
    // setState replaces the scroller's content but keeps the element.
    new ResizeObserver(place).observe($("editorView"));
    window.addEventListener("resize", place);
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && shown && !document.querySelector(".menu:not([hidden])") && !e.target.closest("#findBar, input, select")) {
        e.preventDefault();
        hide(true);
      }
    });
  }

  window.faktCard = { show, hide, place, edited, attach, shownIndex: () => (shown ? shown.index : -1),
    // The card open under a row of the table: its finding and its list item.
    rowCard: () => (shown?.row ? { index: shown.index, item: shown.row } : null) };
})();
