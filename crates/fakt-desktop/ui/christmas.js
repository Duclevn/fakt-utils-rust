// The Christmas appearance's moving decorations (ChristmasDecor, ChristmasStreet): falling snow in the
// top bar and on the start screen, the street along the bottom of the start screen with its twinkling
// bulbs and gold snowflakes, and the string of lights on the status bar. The frost beside the search
// field, the Santa hat and the holly are drawn by fx.css. None of it takes the mouse or covers a control,
// and none of it shows outside the Christmas appearance.
//
// Snow falls and lights twinkle only while "Falling snow" is checked, the system does not ask for reduced
// motion and the window has the focus; with reduced motion the flakes stay where they are and the lights
// stay lit.
(() => {
  const SNOW_KEY = "fakt.fallingSnow";
  const html = document.documentElement;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  const active = () => html.dataset.theme === "christmas";
  const snowWanted = () => localStorage.getItem(SNOW_KEY) !== "false";
  const shown = () => active() && snowWanted();
  const running = () => shown() && !reduced.matches && document.hasFocus() && !document.hidden;
  const $ = (id) => document.getElementById(id);

  // A small seeded generator, so the flakes start in the same places every time (Java's Random(11)).
  function seeded(seed) {
    let s = seed >>> 0;
    return () => {
      s = (s * 1664525 + 1013904223) >>> 0;
      return s / 4294967296;
    };
  }

  // A layer of falling snow over its host; flakes that would cross one of the `avoid` elements are not drawn.
  function snowLayer(host, count, colour, maxRadius, speed, avoid) {
    const canvas = document.createElement("canvas");
    canvas.className = "xmas-snow";
    canvas.setAttribute("aria-hidden", "true");
    host.prepend(canvas);
    const random = seeded(11);
    const flakes = Array.from({ length: count }, () => ({
      x: 0, y: 0,
      r: 0.8 + random() * (maxRadius - 0.8),
      v: (6 + random() * 10) * speed,
      phase: random() * Math.PI * 2,
      alpha: 0.55 + random() * 0.4,
    }));
    let seededSize = false, last = 0, lastDraw = 0, frame = 0;

    function size() {
      const w = host.clientWidth, h = host.clientHeight;
      const ratio = window.devicePixelRatio || 1;
      if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
        canvas.width = Math.round(w * ratio);
        canvas.height = Math.round(h * ratio);
      }
      if (!seededSize && w > 0 && h > 0) {
        for (const f of flakes) { f.x = random() * w; f.y = random() * h; }
        seededSize = true;
      }
      return { w, h, ratio };
    }

    function draw(dt, time) {
      const { w, h, ratio } = size();
      const g = canvas.getContext("2d");
      g.setTransform(ratio, 0, 0, ratio, 0, 0);
      g.clearRect(0, 0, w, h);
      if (!shown() || w === 0 || h === 0) return;
      const origin = canvas.getBoundingClientRect();
      const zoom = parseFloat(html.style.zoom) || 1;
      const blocked = avoid().filter((e) => e && e.offsetParent !== null).map((e) => {
        const r = e.getBoundingClientRect();
        return { l: (r.left - origin.left) / zoom, t: (r.top - origin.top) / zoom, r: (r.right - origin.left) / zoom, b: (r.bottom - origin.top) / zoom };
      });
      const margin = maxRadius + 1.5;
      g.fillStyle = colour;
      for (const f of flakes) {
        f.y += f.v * dt;
        if (f.y > h + 4) { f.y = -4; f.x = random() * w; }
        const fx = f.x + Math.sin(f.phase + time * 0.6) * 6;
        if (blocked.some((b) => fx > b.l - margin && fx < b.r + margin && f.y > b.t - margin && f.y < b.b + margin)) continue;
        g.globalAlpha = f.alpha;
        g.beginPath();
        g.arc(fx, f.y, f.r, 0, Math.PI * 2);
        g.fill();
      }
      g.globalAlpha = 1;
    }

    function tick(now) {
      frame = 0;
      if (!running()) { last = 0; draw(0, now / 1000); return; }
      // At most 30 frames a second.
      if (now - lastDraw >= 33) {
        const dt = last === 0 ? 0 : Math.min(0.1, (now - last) / 1000);
        last = now;
        lastDraw = now;
        draw(dt, now / 1000);
      }
      frame = requestAnimationFrame(tick);
    }

    return {
      refresh() {
        canvas.hidden = !shown();
        if (!frame) frame = requestAnimationFrame(tick);
      },
    };
  }

  // The street along the bottom of the start screen, read when the Christmas appearance first shows it.
  const start = $("start");
  const scene = document.createElement("div");
  scene.className = "xmas-scene";
  scene.setAttribute("aria-hidden", "true");
  scene.innerHTML = `<div class="xmas-dust xmas-west"></div><div class="xmas-dust xmas-east"></div><div class="xmas-street"></div><div class="xmas-street xmas-bulbs"></div>`;
  start.prepend(scene);
  let sceneLoaded = false;
  async function loadScene() {
    if (sceneLoaded) return;
    sceneLoaded = true;
    try {
      // The street and the snowflakes are pictures, drawn once; the bulbs that twinkle are shapes of the page.
      scene.querySelector(".xmas-street").innerHTML = `<img src="christmas/street.svg" alt="">`;
      for (const d of scene.querySelectorAll(".xmas-dust")) d.innerHTML = `<img src="christmas/dust.svg" alt="">`;
      scene.querySelector(".xmas-bulbs").innerHTML = await fetch("christmas/bulbs.svg").then((r) => r.text());
      placeScene();
    } catch (_) {
      sceneLoaded = false;
    }
  }

  // ChristmasStreet.scene's layout: the street spans the width at the bottom; the gold snowflakes stand in
  // the upper sky at both sides, smaller in a narrower window and gone when the commands need the room.
  // StartScreen.placeOverStreet: the content stands in the sky, clear of the gables and lights.
  const WIDTH = 1440, HEIGHT = 420, CLEAR_TOP = 166, DUST_W = 260, DUST_H = 380;
  function placeScene() {
    const w = start.clientWidth, h = start.clientHeight;
    if (!w || !h) return;
    const share = w >= 1120 ? 0.19 : w >= 940 ? 0.12 : 0;
    for (const [d, east] of [[scene.querySelector(".xmas-west"), false], [scene.querySelector(".xmas-east"), true]]) {
      d.hidden = share === 0;
      if (!share) continue;
      const boxW = w * share, boxH = h * 0.45;
      const k = Math.min(boxW / DUST_W, boxH / DUST_H);
      const inset = (boxW - DUST_W * k) / 2, drop = (boxH - DUST_H * k) / 2;
      d.style.width = `${DUST_W * k}px`;
      d.style.height = `${DUST_H * k}px`;
      d.style.top = `${h * (east ? 0.09 : 0.04) + drop}px`;
      d.style[east ? "right" : "left"] = `${inset}px`;
    }
    start.style.setProperty("--xmas-top", `${Math.min(Math.max(0.2 * h - 97, 44), 92)}px`);
    start.style.setProperty("--xmas-clear", `${(HEIGHT - CLEAR_TOP) * w / WIDTH}px`);
  }
  new ResizeObserver(placeScene).observe(start);

  // A wire with small bulbs along the top of the status bar; one bulb in three dims now and then.
  const bar = document.querySelector(".status-bar");
  const lights = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  lights.classList.add("xmas-lights");
  lights.setAttribute("aria-hidden", "true");
  bar.prepend(lights);
  const COLOURS = ["#ff5a5f", "#f2c14e", "#ffffff", "#7fe0a8"];
  let builtWidth = -1;
  function buildLights() {
    const width = bar.clientWidth;
    if (width === builtWidth || !width) return;
    builtWidth = width;
    const gap = 34;
    let wire = "M0 1.5";
    let bulbs = "";
    for (let x = gap / 2, i = 0; x < width; x += gap, i++) {
      wire += ` Q${x - gap / 4} 4.2 ${x} 3.2 Q${x + gap / 4} 4.2 ${x + gap / 2} 1.5`;
      const c = COLOURS[i % COLOURS.length];
      bulbs += `<circle class="xmas-glow" cx="${x}" cy="6.6" r="3.4" fill="${c}" fill-opacity="0.25"/>`
        + `<ellipse cx="${x}" cy="6.6" rx="2.1" ry="2.9" fill="${c}"/>`
        + `<rect x="${x - 1.3}" y="2.6" width="2.6" height="2" fill="#0f3a28"/>`;
    }
    lights.setAttribute("viewBox", `0 0 ${width} 10`);
    lights.innerHTML = `<path d="${wire}" fill="none" stroke="#0f3a28" stroke-width="1"/>${bulbs}`;
  }
  new ResizeObserver(buildLights).observe(bar);
  const twinkle = seeded(5);
  setInterval(() => {
    const on = active() && running();
    for (const glow of lights.querySelectorAll(".xmas-glow")) glow.style.opacity = on && twinkle() < 0.3 ? "0.45" : "1";
  }, 700);

  const topBar = $("topBar");
  const barSnow = snowLayer(topBar, 26, "#ffffff", 1.7, 1, () => [...topBar.querySelectorAll(".top-bar-menu-bar, #barLookupForm, #themeBtn, .window-controls, #langBtn")]);
  const startSnow = snowLayer(start, 70, "#d9c2a2", 2.4, 1.2, () => [start.querySelector(".start-content")]);

  function refresh() {
    const on = active();
    html.classList.toggle("xmas-still", !running());
    if (on) {
      loadScene();
      buildLights();
    }
    barSnow.refresh();
    startSnow.refresh();
  }

  // Tools > Appearance > Falling snow, which applies to Christmas.
  window.faktChristmas = {
    snowWanted,
    setSnow(on) {
      localStorage.setItem(SNOW_KEY, on ? "true" : "false");
      refresh();
    },
  };
  new MutationObserver(refresh).observe(html, { attributes: true, attributeFilter: ["data-theme"] });
  reduced.addEventListener("change", refresh);
  window.addEventListener("focus", refresh);
  window.addEventListener("blur", refresh);
  document.addEventListener("visibilitychange", refresh);
  refresh();
})();
