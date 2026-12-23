// The PDF view: the original PDF of a hybrid invoice, or the invoice drawn from its XML, one page at
// a time with zoom, as the Java app shows them. pdf.js (Apache-2.0) draws the pages.
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);
  let lib = null;
  async function pdfjs() {
    if (!lib) {
      lib = await import("./vendor/pdfjs/pdf.min.js");
      lib.GlobalWorkerOptions.workerSrc = "./vendor/pdfjs/pdf.worker.min.js";
    }
    return lib;
  }

  const ZOOMS = [0.5, 0.67, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
  const view = { doc: null, page: 1, zoom: 1, token: 0, rendering: null };

  function labels() {
    const n = view.doc ? view.doc.numPages : 0;
    $("pageLabel").textContent = n ? `${window.faktI18n ? window.faktI18n.t("Page") : "Page"} ${view.page} / ${n}` : "";
    $("zoomLabel").textContent = n ? `${Math.round(view.zoom * 100)}%` : "";
    $("pagePrev").disabled = !n || view.page <= 1;
    $("pageNext").disabled = !n || view.page >= n;
    $("zoomOut").disabled = !n || view.zoom <= ZOOMS[0];
    $("zoomIn").disabled = !n || view.zoom >= ZOOMS[ZOOMS.length - 1];
    $("printButton").disabled = !n;
  }

  async function draw() {
    if (!view.doc) return;
    const token = view.token;
    const page = await view.doc.getPage(view.page);
    if (token !== view.token) return;
    const ratio = window.devicePixelRatio || 1;
    const viewport = page.getViewport({ scale: view.zoom * (96 / 72) });
    const canvas = $("pdfCanvas");
    canvas.width = Math.floor(viewport.width * ratio);
    canvas.height = Math.floor(viewport.height * ratio);
    canvas.style.width = `${Math.floor(viewport.width)}px`;
    canvas.style.height = `${Math.floor(viewport.height)}px`;
    if (view.rendering) view.rendering.cancel();
    const task = page.render({
      canvasContext: canvas.getContext("2d"),
      viewport,
      transform: ratio !== 1 ? [ratio, 0, 0, ratio, 0, 0] : null,
    });
    view.rendering = task;
    try {
      await task.promise;
    } catch (_) {
      /* cancelled by a newer page or zoom */
    }
    // Only the shown page stays drawn: pdf.js can drop its fonts and operator lists.
    page.cleanup();
    labels();
  }

  function message(text) {
    $("pdfMessage").textContent = text || "";
    $("pdfMessage").hidden = !text;
    $("pdfCanvas").hidden = !!text;
  }

  async function show(bytes) {
    const token = ++view.token;
    message("");
    // The page before stays on screen until the new one is drawn, but it is not printed as the new one.
    if (view.doc) view.doc.destroy();
    view.doc = null;
    labels();
    try {
      const pdf = await pdfjs();
      const doc = await pdf.getDocument({
        data: new Uint8Array(bytes),
        isEvalSupported: false,
        standardFontDataUrl: "./vendor/pdfjs/standard_fonts/",
      }).promise;
      if (token !== view.token) {
        doc.destroy();
        return;
      }
      view.doc = doc;
      view.page = 1;
      $("pdfView").scrollTop = 0;
      await draw();
    } catch (e) {
      if (token === view.token) message(`The PDF could not be shown: ${e && e.message ? e.message : e}`);
    }
    labels();
  }

  function clear(text) {
    ++view.token;
    if (view.doc) view.doc.destroy();
    view.doc = null;
    message(text || "");
    labels();
  }

  function step(dir) {
    if (!view.doc) return;
    const next = Math.min(Math.max(1, view.page + dir), view.doc.numPages);
    if (next !== view.page) {
      view.page = next;
      $("pdfView").scrollTop = 0;
      draw();
    }
  }

  function zoom(dir) {
    const i = ZOOMS.findIndex((z) => z >= view.zoom - 1e-9);
    view.zoom = ZOOMS[Math.min(Math.max(0, (i < 0 ? ZOOMS.length - 1 : i) + dir), ZOOMS.length - 1)];
    draw();
  }

  // FacturxDesktopApp.printDocument / PdfPrinter: every page of the shown PDF goes to the system
  // print dialog. A page is centred on the sheet and shrunk only when it does not fit; a landscape
  // page is turned to the portrait sheet (PdfPrinter.orientAnnex).
  const PRINT_SCALE = 150 / 72;
  let printing = false;

  function printClear() {
    const area = $("printArea");
    for (const img of area.querySelectorAll("img")) URL.revokeObjectURL(img.src);
    area.replaceChildren();
  }

  async function print() {
    if (!view.doc || printing) return false;
    printing = true;
    const doc = view.doc;
    try {
      printClear();
      const area = $("printArea");
      for (let n = 1; n <= doc.numPages; n++) {
        const page = await doc.getPage(n);
        const base = page.getViewport({ scale: 1 });
        const turn = base.width > base.height;
        const viewport = page.getViewport({ scale: PRINT_SCALE, rotation: (page.rotate + (turn ? 90 : 0)) % 360 });
        const canvas = document.createElement("canvas");
        canvas.width = Math.ceil(viewport.width);
        canvas.height = Math.ceil(viewport.height);
        await page.render({ canvasContext: canvas.getContext("2d"), viewport, intent: "print" }).promise;
        const blob = await new Promise((ok) => canvas.toBlob(ok, "image/png"));
        const img = new Image();
        img.src = URL.createObjectURL(blob);
        // The page's own size in points, so the sheet shrinks it only when it is larger.
        img.style.width = `${(viewport.width / PRINT_SCALE).toFixed(2)}pt`;
        img.alt = "";
        await img.decode();
        const sheet = document.createElement("div");
        sheet.className = "print-sheet";
        sheet.append(img);
        area.append(sheet);
      }
      await invoke("print_window");
      return true;
    } finally {
      printing = false;
    }
  }
  window.addEventListener("afterprint", printClear);

  $("pagePrev").addEventListener("click", () => step(-1));
  $("pageNext").addEventListener("click", () => step(1));
  $("zoomOut").addEventListener("click", () => zoom(-1));
  $("zoomIn").addEventListener("click", () => zoom(1));
  $("pdfView").addEventListener("keydown", (e) => {
    if (e.key === "PageDown" || e.key === "ArrowRight") { e.preventDefault(); step(1); }
    else if (e.key === "PageUp" || e.key === "ArrowLeft") { e.preventDefault(); step(-1); }
  });

  window.faktViewer = { show, clear, message, print, hasDocument: () => !!view.doc, isPrinting: () => printing };
})();
