"use strict";

// Ondas da voz do ator e da dublagem, uma em cima da outra.
// Usado pelo aplicativo (Personagens e falas) e pela página gravada por
// `dub compare --project P --wave ondas.html`: é o mesmo arquivo nos dois.
//
// waveView(root, wave) monta a vista dentro de `root`. `wave` é o que
// `dub_runtime::wave::wave` devolve.

const WAVE_CSS = `
.wave-view { --wave-surface: #ffffff; --wave-text: #191919; --wave-muted: #666666; --wave-grid: #e6e6e6;
  --wave-actor: #257de0; --wave-dub: #f47230; --wave-gap: #191919; --wave-band: #f4f4f4;
  color: var(--wave-text); font-size: 14px; line-height: 1.45; }
@media (prefers-color-scheme: dark) {
  .wave-view { --wave-surface: #191919; --wave-text: #efefef; --wave-muted: #9c9c9c; --wave-grid: #383838;
    --wave-actor: #338ced; --wave-dub: #e76624; --wave-gap: #efefef; --wave-band: #222222; }
}
.wave-view .wave-tiles { display: flex; gap: 28px; margin: 12px 0 10px; flex-wrap: wrap; }
.wave-view .wave-tiles b { display: block; font-size: 22px; font-weight: 600; }
.wave-view .wave-tiles span { color: var(--wave-muted); font-size: 12px; }
.wave-view .wave-bar { display: flex; gap: 8px; align-items: center; margin: 10px 0; flex-wrap: wrap; }
.wave-view .wave-bar button { font: inherit; color: var(--wave-text); background: var(--wave-surface);
  border: 1px solid var(--wave-grid); border-radius: 6px; padding: 4px 12px; cursor: pointer; }
.wave-view .wave-bar button:hover { border-color: var(--wave-muted); }
.wave-view .wave-legend { display: flex; gap: 18px; margin-left: auto; color: var(--wave-muted); font-size: 12px; }
.wave-view .wave-legend i { display: inline-block; width: 10px; height: 10px; border-radius: 2px; margin-right: 6px; vertical-align: -1px; }
.wave-view .wave-wrap { display: grid; grid-template-columns: 92px 1fr; }
.wave-view .wave-labels { position: relative; height: 330px; font-size: 12px; color: var(--wave-muted); }
.wave-view .wave-labels div { position: absolute; right: 10px; text-align: right; transform: translateY(-50%); }
.wave-view .wave-labels .strong { color: var(--wave-text); font-size: 13px; }
.wave-view .wave-scroll { overflow-x: auto; overflow-y: hidden; border-left: 1px solid var(--wave-grid); }
.wave-view canvas { display: block; }
.wave-view .wave-tip { position: fixed; pointer-events: none; background: var(--wave-surface); color: var(--wave-text);
  border: 1px solid var(--wave-grid); border-radius: 6px; padding: 6px 9px; font-size: 12px; max-width: 340px;
  box-shadow: 0 2px 10px rgba(0,0,0,.14); display: none; z-index: 20; }
.wave-view .wave-tip small { color: var(--wave-muted); display: block; }
.wave-view table.wave-table { border-collapse: collapse; margin-top: 16px; font-size: 13px; }
.wave-view .wave-table th, .wave-view .wave-table td { text-align: left; padding: 4px 16px 4px 0; border-bottom: 1px solid var(--wave-grid); }
.wave-view .wave-table th { color: var(--wave-muted); font-weight: 500; }
.wave-view .wave-table .num { text-align: right; font-variant-numeric: tabular-nums; }
.wave-view .wave-table tr.row { cursor: pointer; }
.wave-view .wave-table tr.row:hover td { background: var(--wave-band); }
`;

const waveClock = (t) => {
  const m = Math.floor(t / 60), s = t - m * 60;
  return m + ":" + (s < 10 ? "0" : "") + s.toFixed(1).replace(".", ",");
};
const waveSecs = (t) => t.toFixed(1).replace(".", ",") + " s";

// Texto cortado com reticências para caber em `room` pixels.
function waveFit(text, room, measure) {
  if (measure(text) <= room) return text;
  let t = text;
  while (t.length > 1 && measure(t + "…") > room) t = t.slice(0, -1);
  return t.length > 1 ? t + "…" : "";
}

function waveView(root, W) {
  const doc = root.ownerDocument;
  if (!doc.getElementById("wave-css")) {
    const style = doc.createElement("style");
    style.id = "wave-css";
    style.textContent = WAVE_CSS;
    doc.head.append(style);
  }
  const el = (tag, cls, text) => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  root.textContent = "";
  root.classList.add("wave-view");

  const tiles = el("div", "wave-tiles");
  for (const [value, label] of [
    [waveSecs(W.mismatch_seconds), "só um dos dois falando"],
    [waveSecs(W.both_seconds), "os dois falando juntos"],
    [waveClock(W.seconds), "duração do vídeo"],
  ]) {
    const tile = el("div");
    tile.append(el("b", "", value), el("span", "", label));
    tiles.append(tile);
  }

  const bar = el("div", "wave-bar");
  const zoomOut = el("button", "", "−"), zoomIn = el("button", "", "+");
  const prev = el("button", "", "◀ desencaixe anterior"), next = el("button", "", "próximo desencaixe ▶");
  zoomOut.title = "Ver mais tempo de uma vez";
  zoomIn.title = "Ver mais detalhe";
  const legend = el("div", "wave-legend");
  for (const [v, label] of [["--wave-actor", "Ator (voz original)"], ["--wave-dub", "Dublagem"], ["--wave-gap", "Só um fala"]]) {
    const item = el("span"), swatch = el("i");
    swatch.style.background = "var(" + v + ")";
    item.append(swatch, label);
    legend.append(item);
  }
  bar.append(zoomOut, zoomIn, prev, next, legend);

  const H = 330, TEXT = 62, ACTOR = 118, MID = 188, DUB = 258, AMP = 46, AXIS = 312;
  const wrap = el("div", "wave-wrap"), labels = el("div", "wave-labels");
  for (const [top, text, strong] of [[ACTOR, "Ator\n(voz original)", true], [MID, "só um fala", false], [DUB, "Dublagem", true]]) {
    const d = el("div", strong ? "strong" : "", text);
    d.style.top = top + "px";
    d.style.whiteSpace = "pre";
    labels.append(d);
  }
  const scroll = el("div", "wave-scroll"), canvas = el("canvas");
  scroll.append(canvas);
  wrap.append(labels, scroll);
  const tip = el("div", "wave-tip");

  const table = el("table", "wave-table"), head = el("tr"), rows = el("tbody");
  for (const [text, cls] of [["Início", "num"], ["Duração", "num"], ["Quem fala sozinho", ""], ["Fala mais próxima", ""]]) head.append(el("th", cls, text));
  const thead = el("thead");
  thead.append(head);
  table.append(thead, rows);
  root.append(tiles, bar, wrap, tip, table);

  const css = (v) => getComputedStyle(root).getPropertyValue(v).trim();
  const lineAt = (t) => W.lines.find((l) => t >= l.start && t < Math.max(l.end, l.dub_end));
  const nearest = (t) => W.lines.reduce((b, l) => (!b || Math.abs(l.start - t) < Math.abs(b.start - t) ? l : b), null);
  let pps = 60; // pixels por segundo

  function draw() {
    const dpr = window.devicePixelRatio || 1, width = Math.ceil(W.seconds * pps) + 40;
    canvas.width = width * dpr;
    canvas.height = H * dpr;
    canvas.style.width = width + "px";
    canvas.style.height = H + "px";
    const g = canvas.getContext("2d");
    g.scale(dpr, dpr);
    g.clearRect(0, 0, width, H);
    const x = (t) => t * pps;
    const measure = (s) => g.measureText(s).width;
    g.font = "11px system-ui, sans-serif";
    g.textBaseline = "alphabetic";
    W.lines.forEach((l, i) => {
      if (i % 2 === 0) {
        g.fillStyle = css("--wave-band");
        g.fillRect(x(l.start), TEXT + 6, x(l.end) - x(l.start), AXIS - TEXT - 6);
      }
      g.fillStyle = css("--wave-grid");
      g.fillRect(x(l.start), TEXT - 44, 1, AXIS - TEXT + 44);
      const after = W.lines[i + 1], room = (after ? x(after.start) : width) - x(l.start) - 8;
      g.fillStyle = css("--wave-muted");
      g.fillText(waveFit(l.character, room, measure), x(l.start) + 4, TEXT - 30);
      g.fillStyle = css("--wave-text");
      g.fillText(waveFit(l.text, room, measure), x(l.start) + 4, TEXT - 14);
    });
    const barWidth = Math.max(1, W.step * pps - 1);
    const lane = (data, mid, color) => {
      g.fillStyle = color;
      for (let i = 0; i < data.length; i++) {
        const h = Math.max(1, (data[i] / 255) * AMP);
        g.fillRect(i * W.step * pps, mid - h, barWidth, h * 2);
      }
    };
    lane(W.original, ACTOR, css("--wave-actor"));
    lane(W.dubbed, DUB, css("--wave-dub"));
    g.fillStyle = css("--wave-gap");
    W.mismatches.forEach(([s, e]) => g.fillRect(x(s), MID - 5, Math.max(2, x(e) - x(s)), 10));
    const every = pps >= 90 ? 1 : pps >= 40 ? 2 : pps >= 18 ? 5 : pps >= 8 ? 10 : 30;
    g.fillStyle = css("--wave-grid");
    g.fillRect(0, AXIS, width, 1);
    g.fillStyle = css("--wave-muted");
    g.textBaseline = "top";
    for (let t = 0; t <= W.seconds; t += every) {
      g.fillRect(x(t), AXIS, 1, 4);
      g.fillText(waveClock(t).replace(",0", ""), x(t) + 3, AXIS + 5);
    }
  }

  function zoom(f) {
    const center = (scroll.scrollLeft + scroll.clientWidth / 2) / pps;
    pps = Math.min(240, Math.max(4, pps * f));
    draw();
    scroll.scrollLeft = center * pps - scroll.clientWidth / 2;
  }
  const goTo = (t) => scroll.scrollTo({ left: Math.max(0, t * pps - scroll.clientWidth / 3), behavior: "smooth" });
  function jump(dir) {
    const now = (scroll.scrollLeft + scroll.clientWidth / 3) / pps;
    const starts = W.mismatches.map((m) => m[0]);
    const target = dir > 0 ? starts.find((s) => s > now + 0.15) : [...starts].reverse().find((s) => s < now - 0.15);
    if (target !== undefined) goTo(target);
  }
  zoomIn.onclick = () => zoom(1.5);
  zoomOut.onclick = () => zoom(1 / 1.5);
  next.onclick = () => jump(1);
  prev.onclick = () => jump(-1);

  canvas.addEventListener("mousemove", (ev) => {
    const r = canvas.getBoundingClientRect(), t = (ev.clientX - r.left) / pps;
    if (t < 0 || t > W.seconds) {
      tip.style.display = "none";
      return;
    }
    const i = Math.floor(t / W.step), a = (W.original[i] || 0) > 20, d = (W.dubbed[i] || 0) > 20, l = lineAt(t);
    const state = a && d ? "os dois falam" : a ? "só o ator fala" : d ? "só a dublagem fala" : "silêncio";
    tip.textContent = "";
    tip.append(el("b", "", waveClock(t) + " · " + state));
    if (l) tip.append(el("small", "", (l.character ? l.character + ": " : "") + l.text));
    tip.style.display = "block";
    tip.style.left = Math.min(ev.clientX + 14, window.innerWidth - tip.offsetWidth - 8) + "px";
    tip.style.top = ev.clientY + 16 + "px";
  });
  canvas.addEventListener("mouseleave", () => (tip.style.display = "none"));

  // Os desencaixes, do maior para o menor.
  [...W.mismatches].sort((a, b) => b[1] - b[0] - (a[1] - a[0])).slice(0, 40).forEach(([s, e, who]) => {
    const tr = el("tr", "row"), l = lineAt(s) || nearest(s);
    tr.append(
      el("td", "num", waveClock(s)),
      el("td", "num", waveSecs(e - s)),
      el("td", "", who === "ator" ? "o ator (dublagem calada)" : "a dublagem (ator calado)"),
      el("td", "", l ? l.text : ""),
    );
    tr.onclick = () => {
      goTo(s);
      wrap.scrollIntoView({ behavior: "smooth", block: "nearest" });
    };
    rows.append(tr);
  });
  if (!W.mismatches.length) {
    const tr = el("tr"), td = el("td", "", "Nenhum trecho em que só um dos dois fala.");
    td.colSpan = 4;
    tr.append(td);
    rows.append(tr);
  }

  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", draw);
  draw();
  return { redraw: draw };
}

if (typeof module !== "undefined") module.exports = { waveView, waveClock, waveSecs, waveFit };
