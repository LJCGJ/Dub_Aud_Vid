// Executar com node --test app/compare.test.cjs
const test = require("node:test");
const assert = require("node:assert/strict");
const analyze = require("./ui/acoustics.js");
const tone = (hz, gain = 0.5, length = 48000) =>
  Float32Array.from({ length }, (_, i) => gain * Math.sin(2 * Math.PI * hz * i / 48000));
const near = (x, expected, tolerance) => assert.ok(x != null && Math.abs(x - expected) < tolerance, String(x));

test("altura, energia e brilho de sinais conhecidos", () => {
  for (const [hz, band] of [[82, 0], [120, 0], [220, 0], [440, 1], [6200, 2]]) {
    const result = analyze(tone(hz));
    if (hz < 600) near(result.f0, hz, 1);
    near(result.centroid, hz, 2);
    near(result.bands[band], 100, 0.1);
    near(result.peak, -6.02, 0.02);
    near(result.rms, -9.03, 0.02);
  }
});

test("a mesma nota com mais harmônicos altera o brilho", () => {
  const x = tone(120), y = tone(360, 0.25);
  const a = analyze(x), b = analyze(x.map((v, i) => v + y[i]));
  near(b.f0, 120, 1);
  near(b.bands[1], 20, 0.1);
  assert.ok(b.centroid > a.centroid + 60);
});

test("tons agudos não viram falsos graves", () => {
  for (const hz of [1000, 6200, 8100]) assert.equal(analyze(tone(hz)).f0, null);
});

test("silêncio e amostra curta não geram altura inventada", () => {
  const silent = analyze(new Float32Array(48000));
  for (const key of ["peak", "rms", "centroid", "f0", "periodic"]) assert.equal(silent[key], null);
  assert.deepEqual(silent.bands, [null, null, null]);
  assert.equal(analyze(tone(120, 0.5, 2400)).f0, null);
});

function mockTab(dubReport) {
  const fs = require("node:fs"), vm = require("node:vm");
  const html = fs.readFileSync(__dirname + "/ui/index.html", "utf8");
  const nodes = {};
  for (const [, id] of html.matchAll(/id="([^"]+)"/g)) {
    assert.ok(!nodes[id], id);
    nodes[id] = {
      style: {},
      replaceChildren(first) { this.options = [first]; this.value = first.value; },
      add(option) { this.options.push(option); },
      getContext: () => ({
        createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4) }),
        putImageData: image => { nodes[id].pixels = image.data; },
      }),
      classList: { add() {}, remove() {}, toggle() {} }, addEventListener() {} };
  }
  const calls = [];
  const context = {
    dubReport,
    document: { addEventListener(name, listener) { this[name] = listener; } },
    Option: class { constructor(text, value) { this.text = text; this.value = value; } },
    clock: String,
    $: s => nodes[s.slice(1)], fileName: x => x, analyzeClip: analyze, cancelAnimationFrame() {},
    lastResult: { video: "b" }, project: { original: "a", output: "b" }, projectDirty: false, show() {},
    invoke: async (name, args) => {
      calls.push(args);
      return Int16Array.from(tone(args.path === "a" ? 120 : 220, 0.5, args.path === "a" ? 48000 : 24000),
        x => x * 32768).buffer;
    },
  };
  vm.runInNewContext(fs.readFileSync(__dirname + "/ui/compare.js", "utf8"), context);
  const run = () => nodes["ab-form"].onsubmit({ preventDefault() {} });
  return { nodes, context, calls, run };
}

test("a aba compara só a parte comum e descarta resultados antigos", async () => {
  const { nodes, calls, run } = mockTab();
  nodes["compare-result"].onclick();
  await run();
  assert.equal(nodes["ab-seek"].max, 0.5);
  assert.match(nodes["ab-values"].innerHTML, /\+100/);
  assert.ok(nodes["ab-map-a"].pixels.length > 0);
  assert.ok(nodes["ab-map-b"].pixels.length > 0);
  assert.match(nodes["ab-match"].textContent, /Semelhança espectral/);
  nodes["ab-embedded"].onclick();
  const pending = run();
  nodes["ab-form"].oninput();
  await pending;
  assert.equal(calls[2].track, 1);
  assert.equal(calls[2].path, "b");
  assert.match(nodes["ab-status"].textContent, /Escolha/);
});

test("envoltória com três ressonâncias sintéticas e fundamental de 100 Hz", () => {
  const target = [500, 1500, 2500];
  const x = new Float32Array(48000);
  for (let h = 1; h <= 45; h++) {
    const gain = target.reduce((s, f) => s + 0.08 * Math.exp(-(((100 * h - f) / 150) ** 2)), 0.02);
    const wave = tone(100 * h, gain / 2);
    for (let i = 0; i < x.length; i++) x[i] += wave[i];
  }
  const m = analyze(x);
  target.forEach((f, i) => near(m.formants[i], f, 5));
  assert.deepEqual(analyze(tone(120)).formants, [null, null, null]);
});

test("harmônico com metade da amplitude e queda de HNR ao adicionar ruído", () => {
  const partial = tone(240, 0.25);
  const clean = tone(120).map((x, i) => x + partial[i]);
  let seed = 7;
  const noisy = clean.map(x => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return x + 0.3 * (seed / 4294967296 - 0.5);
  });
  const a = analyze(clean), b = analyze(noisy);
  near(a.harmonics[0], -6.02, 0.1);
  assert.ok(b.hnr != null && a.hnr > b.hnr + 10);
  near(b.hnr, 13.2, 2);
});

test("índice espectral ignora ganho, distingue bandas e rejeita silêncio", () => {
  const profile = analyze(tone(120)).profile;
  near(analyze.spectralMatch(profile, analyze(tone(120, 0.1)).profile), 1, 0.001);
  near(analyze.spectralMatch(profile, analyze(tone(440)).profile), 0, 0.01);
  assert.equal(analyze.spectralMatch(profile, analyze(tone(120, 0)).profile), null);
});

test("espectrograma mantém pausas e localiza o tom em frequência", () => {
  const x = new Float32Array(96000);
  x.set(tone(1025), 48000);
  const { columns } = analyze(x);
  assert.ok(columns[0].every(x => !x));
  const last = columns.at(-1);
  assert.equal(last.indexOf(Math.max(...last)), 20);
  assert.ok(last[20] > 225);
});

function voicePacket(code, score = 0) {
  const packet = new ArrayBuffer(8 + 48000 * 8);
  const header = new DataView(packet);
  header.setUint32(0, code, true);
  header.setFloat32(4, score, true);
  const samples = new Float32Array(packet, 8);
  samples.set(tone(120));
  samples.set(tone(220), 48000);
  return packet;
}

test("seleção por personagem usa a janela da fala e mantém o sinal do cosseno", async () => {
  const { nodes, context, run } = mockTab();
  context.project.characters = [{ name: "Narrador", character_id: "c1" }];
  context.project.lines = [
    { segment_id: "s1", character_id: "c1", number: 1, start: 2.25, end: 3.25, text: "Oi" },
    { segment_id: "s2", character_id: "c2", number: 2, start: 4, end: 6, text: "Olá" },
  ];
  context.document["ab-project-update"]();
  nodes["ab-character"].value = "c1";
  nodes["ab-character"].onchange();
  assert.equal(nodes["ab-line"].options.length, 2);
  nodes["ab-line"].value = "s1";
  nodes["ab-line"].onchange();
  assert.equal(nodes["ab-mode"].value, "voice");
  let request;
  context.invoke = async (name, args) => {
    request = { name, ...args };
    return voicePacket(0, -0.25);
  };
  await run();
  assert.deepEqual(request, { name: "comparison_voices", original: "a", dubbed: "b", track: 0, start: 2.25, duration: 1 });
  assert.match(nodes["ab-voice-score"].textContent, /-0,250/);
  assert.match(nodes["ab-values"].innerHTML, /\+100/);
});

test("sem vetor válido, exibe a causa e mantém o áudio separado", async () => {
  const { nodes, context, run } = mockTab();
  nodes["compare-result"].onclick();
  nodes["ab-mode"].value = "voice";
  for (const [code, reason] of [[1, /longa/], [2, /wespeaker_en/], [3, /Falha/]]) {
    context.invoke = async () => voicePacket(code);
    await run();
    assert.match(nodes["ab-voice-score"].textContent, reason);
    assert.equal(nodes["ab-seek"].max, 1);
    assert.match(nodes["ab-status"].textContent, /Vozes isoladas/);
  }
});

test("falha do separador e resposta truncada não simulam uma comparação", async () => {
  const { nodes, context, run } = mockTab();
  nodes["compare-result"].onclick();
  nodes["ab-mode"].value = "voice";
  context.invoke = async () => { throw new Error("Instale Kim_Vocal_2"); };
  await run();
  assert.match(nodes["ab-status"].textContent, /Kim_Vocal_2/);
  context.invoke = async () => new ArrayBuffer(8);
  await run();
  assert.match(nodes["ab-status"].textContent, /incompleta/);
  assert.equal(nodes["ab-run"].disabled, false);
});

test("relatório autônomo do CLI abre sem Tauri e exibe a análise A/B", () => {
  const hex = Buffer.from(voicePacket(0, 0.375)).toString("hex");
  const { nodes, calls } = mockTab({ isolated: true, hex });
  assert.equal(calls.length, 0);
  assert.match(nodes["ab-voice-score"].textContent, /0,375/);
  assert.match(nodes["ab-values"].innerHTML, /\+100/);
  assert.equal(nodes["ab-seek"].max, 1);
  assert.ok(nodes["ab-map-b"].pixels.length > 0);
});

test("prévia não redubla, troca de personagem invalida e aplicar envia uma vez", async () => {
  const { nodes, context } = mockTab();
  context.project.dir = "p";
  context.project.characters = [{ name: "Narrador", character_id: "c1" }];
  context.project.lines = [];
  context.document["ab-project-update"]();
  nodes["ab-character"].value = "c1";
  nodes["ab-character"].onchange();
  const change = { character: "c1", revision: "v1", profile: { semitones: 1, tilt: 0.2, bass_db: -1, speed: 1.05 } };
  let applied = 0;
  context.startRedub = value => { assert.equal(value, change); applied++; };
  context.invoke = async (name, args) => {
    assert.equal(name, "tuning_preview");
    assert.equal(args.character, "c1");
    return { name: "Narrador", used: 2, total: 3, original_hz: 130, synthetic_hz: 120, change };
  };
  await nodes["ab-suggest"].onclick();
  assert.match(nodes["ab-advice"].textContent, /2 de 3/);
  assert.equal(applied, 0);
  nodes["ab-character"].onchange();
  nodes["ab-apply"].onclick();
  assert.equal(applied, 0);
  await nodes["ab-suggest"].onclick();
  nodes["ab-apply"].onclick();
  nodes["ab-apply"].onclick();
  assert.equal(applied, 1);
});

test("ondas: relógio, segundos e texto cortado para caber", () => {
  const { waveClock, waveSecs, waveFit } = require("./ui/wave.js");
  assert.equal(waveClock(0), "0:00,0");
  assert.equal(waveClock(98.64), "1:38,6");
  assert.equal(waveSecs(7.94), "7,9 s");
  const measure = (s) => s.length * 6;
  assert.equal(waveFit("Acabamos.", 100, measure), "Acabamos.");
  assert.equal(waveFit("Estou tendo pesadelos", 60, measure), "Estou ten…");
  assert.equal(waveFit("Obrigado.", 8, measure), "");
});

test("perguntas: a próxima é a primeira da fila que ainda vale", () => {
  const { nextDoubt, doubtClock } = require("./ui/doubts.js");
  const queue = ["repeat:SEG_0009", "speaker:SEG_0008", "speaker:SEG_0015"];
  const all = queue.map((id) => ({ id }));
  assert.equal(nextDoubt(queue, all).id, "repeat:SEG_0009");
  // Tirar a fala repetida desfez a pergunta sobre de quem ela era.
  assert.equal(nextDoubt(queue.slice(1), [{ id: "speaker:SEG_0015" }]).id, "speaker:SEG_0015");
  assert.equal(nextDoubt([], all), null);
  assert.equal(doubtClock(116.6), "1:56");
});
