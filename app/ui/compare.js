"use strict";

(() => {
  const form = $("#ab-form"), status = $("#ab-status"), seek = $("#ab-seek");
  const track = $("#ab-track"), start = $("#ab-start"), duration = $("#ab-duration");
  const files = [$("#ab-a"), $("#ab-b")];
  let paths = ["", ""], version = 0, clips = [], context, source, origin, frame, playing;

  function position() {
    const offset = (100 * Number(seek.value) / (Number(seek.max) || 1)) + "%";
    $("#ab-head-a").style.left = $("#ab-head-b").style.left = offset;
    $("#ab-position").textContent = (source ? "AB"[playing] + " · " : "") +
      Number(seek.value).toFixed(2) + " / " + Number(seek.max).toFixed(2) + " s";
  }

  function stop(reset = true) {
    cancelAnimationFrame(frame);
    if (source) {
      source.onended = null;
      source.stop();
      source.disconnect();
      source = null;
    }
    if (reset) seek.value = 0;
    position();
  }

  function tick() {
    seek.value = context.currentTime - origin;
    position();
    frame = requestAnimationFrame(tick);
  }

  function play(index) {
    stop(false);
    try {
      context ??= new AudioContext();
      context.resume().catch(() => { status.textContent = "Não foi possível iniciar a saída de áudio."; });
      const clip = clips[index];
      const buffer = context.createBuffer(1, clip.length, 48000);
      buffer.copyToChannel(clip, 0);
      source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      playing = index;
      if (+seek.value >= buffer.duration) seek.value = 0;
      origin = context.currentTime - Number(seek.value);
      source.onended = () => { source.disconnect(); source = null; stop(); };
      source.start(0, Number(seek.value));
      tick();
    } catch (e) {
      status.textContent = "Falha na reprodução. " + e;
    }
  }

  $("#ab-play-a").onclick = () => play(0);
  $("#ab-play-b").onclick = () => play(1);
  $("#ab-stop").onclick = () => stop();
  seek.oninput = () => source ? play(playing) : position();

  // O relatório do CLI inclui só o trecho solicitado. Funciona sem Tauri.
  if (globalThis.dubReport) {
    const { hex, isolated } = globalThis.dubReport;
    const bytes = new Uint8Array(hex.length / 2);
    for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(hex.slice(2 * i, 2 * i + 2), 16);
    const pair = decodeVoices(bytes.buffer);
    clips = pair.clips;
    $("#ab-voice-report").classList.toggle("hidden", !isolated);
    $("#ab-voice-score").textContent = pair.label;
    report(...clips.map(analyzeClip));
    return;
  }

  function clear() {
    version++;
    stop();
    clips = [];
    $("#ab-report").classList.add("hidden");
    status.textContent = "Escolha de 0,05 a 15 segundos. Alterne entre A e B durante a reprodução.";
    files.forEach((button, i) => {
      button.title = paths[i];
      button.textContent = fileName(paths[i]) || (i ? "Escolher dublado" : "Escolher original");
    });
    $("#ab-embedded").disabled = !paths[1];
  }

  const mode = $("#ab-mode"), character = $("#ab-character"), lineSelect = $("#ab-line");
  let displayedProject = null, proposal = null, generation = 0;
  function invalidate() {
    generation++;
    proposal = null;
    $("#ab-advice").textContent = "";
    $("#ab-apply").classList.add("hidden");
    const c = project?.characters?.find(c => c.character_id === character.value);
    $("#ab-suggest").disabled = !c;
    if (c?.tuning) $("#ab-advice").textContent = "Há um perfil aplicado a este personagem.";
    $("#ab-reset").disabled = !c?.tuning;
  }

  async function suggest(reset) {
    invalidate();
    const request = generation;
    const advice = $("#ab-advice");
    advice.textContent = "Conferindo as falas do projeto…";
    try {
      const result = await invoke("tuning_preview", { dir: project.dir, character: character.value, reset });
      if (generation !== request) return;
      const t = result.change.profile;
      const fmt = n => n.toLocaleString("pt-BR", { maximumFractionDigits: 2, signDisplay: "exceptZero" });
      advice.textContent = result.name + " · " + (t ?
        `${result.used} de ${result.total} falas usadas. Mediana original ${Math.round(result.original_hz)} Hz, síntese ${Math.round(result.synthetic_hz)} Hz. ` +
        `Tom ${fmt(t.semitones)} semitons · graves ${fmt(t.bass_db)} dB · inclinação espectral ${fmt(t.tilt)} · velocidade ${fmt(100 * (t.speed - 1))}%. ` +
        "O encaixe pode limitar a velocidade." + (result.separated ? "" : " Fundo presente na referência, confira a sugestão.") :
        "Remover o perfil e voltar ao ajuste automático.");
      proposal = result.change;
      $("#ab-apply").classList.remove("hidden");
    } catch (e) {
      if (generation === request) advice.textContent = String(e);
    }
  }
  $("#ab-suggest").onclick = () => suggest(false);
  $("#ab-reset").onclick = () => suggest(true);
  $("#ab-apply").onclick = () => {
    if (!proposal || proposal.character !== character.value) return;
    const change = proposal;
    invalidate();
    show("dub");
    startRedub(change);
  };

  function fillLines() {
    invalidate();
    const lines = project.lines.filter(l => !character.value || l.character_id === character.value);
    lineSelect.replaceChildren(new Option("Selecionar fala…", ""));
    for (const l of lines) {
      const label = l.singing ? " · canto original" : l.needs_review ? " · revisar" : "";
      lineSelect.add(new Option(`${clock(l.start)} · ${l.number}${label} · ${l.text || l.source}`, l.segment_id));
    }
  }

  document.addEventListener("ab-project-update", () => {
    $("#ab-project").classList.toggle("hidden", !project?.output);
    if (displayedProject === project) return;
    displayedProject = project;
    invalidate();
    $("#ab-tuning").classList.toggle("hidden", !project?.output);
    if (!project?.output) return;
    character.replaceChildren(new Option("Todos os personagens", ""));
    for (const c of project.characters) character.add(new Option(c.name, c.character_id));
    fillLines();
    if (paths[1] === project.output) clear();
  });

  character.onchange = fillLines;
  lineSelect.onchange = () => {
    const line = project.lines.find(l => l.segment_id === lineSelect.value);
    if (line) open(project.original, project.output, line);
  };
  form.oninput = event => {
    if ([start, duration, track].includes(event?.target)) lineSelect.value = "";
    clear();
  };
  files.forEach((button, i) => {
    button.onclick = async () => {
      try {
        const path = await invoke("pick_comparison");
        if (!path) return;
        lineSelect.value = "";
        paths[i] = path;
        if (!i) track.value = "0";
        clear();
      } catch (e) { status.textContent = String(e); }
    };
  });
  $("#ab-embedded").onclick = () => {
    lineSelect.value = "";
    paths[0] = paths[1];
    track.value = "1";
    clear();
  };

  function open(original, output, line) {
    paths = [original || output, output];
    track.value = original ? "0" : "1";
    start.value = line?.start ?? 0;
    duration.value = line ? Math.min(15, Math.max(0.05, +(line.end - line.start).toFixed(4))) : 8;
    clear();
    show("compare");
    if (project?.output === output && project.lines) {
      character.value = line?.character_id || "";
      fillLines();
      lineSelect.value = line?.segment_id || "";
    }
    mode.value = line && !line.singing ? "voice" : "mix";
    status.textContent = "Comparação com a última exportação." +
      (line?.singing ? " Canto preservado na exportação." : "") +
      (line && line.end - line.start > 15 ? " Selecionados os primeiros 15 segundos da fala." : "") +
      (projectDirty ? " Reduble para ouvir as edições pendentes." : "");
  }

  $("#compare-result").onclick = () => {
    if (lastResult) open(project?.output === lastResult.video ? project.original : null, lastResult.video);
  };
  $("#project-card").addEventListener("click", event => {
    const button = event.target.closest("[data-compare]");
    if (button && project?.output) open(project.original, project.output,
      project.lines.find(l => l.segment_id === button.dataset.compare));
  });

  function spectrogram(canvas, columns, seconds) {
    canvas.width = Math.max(1, columns.length);
    canvas.height = 160;
    const ctx = canvas.getContext("2d");
    const image = ctx.createImageData(canvas.width, canvas.height);
    const stops = [[8, 13, 33], [48, 77, 151], [28, 195, 192], [255, 228, 144]];
    for (let x = 0; x < canvas.width; x++) {
      // Alinha a janela mais próxima ao instante exibido, inclusive nas bordas.
      const time = (x + 0.5) * seconds / canvas.width;
      const column = columns[Math.max(0, Math.min(columns.length - 1, Math.round((time - 2048 / 48000) / 0.04)))];
      for (let y = 0; y < canvas.height; y++) {
        const t = (column?.[y] || 0) / 85;
        const i = Math.min(2, Math.floor(t));
        const base = 4 * ((canvas.height - y - 1) * canvas.width + x);
        for (let c = 0; c < 3; c++) {
          image.data[base + c] = stops[i][c] + (stops[i + 1][c] - stops[i][c]) * (t - i);
        }
        image.data[base + 3] = 255;
      }
    }
    ctx.putImageData(image, 0, 0);
  }

  function report(a, b) {
    spectrogram($("#ab-map-a"), a.columns, a.seconds);
    spectrogram($("#ab-map-b"), b.columns, b.seconds);
    const score = analyzeClip.spectralMatch(a.profile, b.profile);
    $("#ab-match").textContent = "Semelhança espectral · " +
      (score == null ? "indisponível" : score.toLocaleString("pt-BR", { minimumFractionDigits: 3, maximumFractionDigits: 3 }) + " de 1");
    const fmt = (x, unit, delta = false) => x == null ? "—" :
      x.toLocaleString("pt-BR", { maximumFractionDigits: 2, signDisplay: delta ? "exceptZero" : "auto" }) + " " + unit;
    const rows = [
      ["F0 média", a.f0, b.f0, "Hz"],
      ["F0 mínima", a.low, b.low, "Hz"],
      ["F0 máxima", a.high, b.high, "Hz"],
      ["Janelas ativas periódicas", a.periodic, b.periodic, "%", "pp"],
      ["Nível médio (RMS)", a.rms, b.rms, "dBFS", "dB"],
      ["Pico", a.peak, b.peak, "dBFS", "dB"],
      ["Centroide espectral", a.centroid, b.centroid, "Hz"],
      ["HNR estimada", a.hnr, b.hnr, "dB"],
      ...a.formants.map((v, i) => [`Formante F${i + 1} · estimativa`, v, b.formants[i], "Hz"]),
      ...a.harmonics.map((v, i) => [`H${i + 2} em relação a H1`, v, b.harmonics[i], "dB"]),
      ["Graves · 20–250 Hz", a.bands[0], b.bands[0], "%", "pp"],
      ["Médios · 250 Hz–4 kHz", a.bands[1], b.bands[1], "%", "pp"],
      ["Agudos · 4–20 kHz", a.bands[2], b.bands[2], "%", "pp"],
    ];
    $("#ab-values").innerHTML = rows.map(([label, x, y, unit, diff = unit]) =>
      `<tr><td>${label}</td><td>${fmt(x, unit)}</td><td>${fmt(y, unit)}</td><td>${fmt(x == null || y == null ? null : y - x, diff, true)}</td></tr>`
    ).join("");
    seek.max = a.seconds;
    position();
    $("#ab-report").classList.remove("hidden");
  }

  // Contrato binário de dub-runtime::comparison::packet.
  function decodeVoices(bytes) {
    if (!bytes || bytes.byteLength < 16 || bytes.byteLength % 8) throw new Error("Resposta de áudio incompleta.");
    const header = new DataView(bytes);
    const code = header.getUint32(0, true), score = header.getFloat32(4, true);
    const messages = [
      "Semelhança vocal · " + score.toLocaleString("pt-BR", { minimumFractionDigits: 3, maximumFractionDigits: 3 }),
      "Sem medida vocal. Escolha uma fala mais longa e audível.",
      "Para comparar as vozes, instale wespeaker_en_voxceleb_resnet34 na aba Modelos.",
      "Falha no WeSpeaker. As vozes separadas continuam disponíveis.",
    ];
    if (code >= messages.length || !Number.isFinite(score) || Math.abs(score) > 1) {
      throw new Error("Resposta inválida na comparação das vozes.");
    }
    const pcm = new Float32Array(bytes, 8);
    return { label: messages[code], clips: [pcm.subarray(0, pcm.length / 2), pcm.subarray(pcm.length / 2)] };
  }

  form.onsubmit = async event => {
    event.preventDefault();
    clear();
    if (!paths.every(Boolean)) {
      status.textContent = "Escolha os dois arquivos ou use a segunda faixa do vídeo dublado.";
      return;
    }
    const id = version, range = { start: +start.value, duration: +duration.value };
    $("#ab-run").disabled = true;
    const isolated = mode.value === "voice";
    status.textContent = isolated ? "Separando as duas vozes na CPU e comparando o trecho…" : "Lendo e analisando as faixas…";
    try {
      let raw;
      if (isolated) {
        const bytes = await invoke("comparison_voices", {
          original: paths[0], dubbed: paths[1], track: +track.value, ...range,
        });
        if (id !== version) return;
        const pair = decodeVoices(bytes);
        raw = pair.clips;
        $("#ab-voice-score").textContent = pair.label;
      } else {
        raw = await Promise.all(paths.map(async (path, i) => {
          try {
            const bytes = await invoke("comparison_pcm", { path, track: i ? 0 : +track.value, ...range });
            return Float32Array.from(new Int16Array(bytes), x => x / 32768);
          } catch (e) { throw new Error((i ? "Dublado — " : "Original — ") + e); }
        }));
      }
      if (id !== version) return;
      const length = Math.min(raw[0].length, raw[1].length);
      clips = raw.map(x => x.subarray(0, length));
      const metrics = clips.map(analyzeClip);
      $("#ab-voice-report").classList.toggle("hidden", !isolated);
      report(...metrics);
      status.textContent = (isolated ? "Vozes isoladas · " : "Mixagem · ") + "Início em " + range.start + " s · " + (length / 48000).toFixed(3) + " s em comum." +
        (length < range.duration * 48000 - 480 ? " Uma faixa terminou antes do fim solicitado." : "") +
        (metrics.some(m => m.f0 == null) ? " F0 indisponível em pelo menos uma faixa. Tente uma fala mais longa e limpa." : "");
    } catch (e) {
      if (id === version) status.textContent = e.message || String(e);
    } finally { $("#ab-run").disabled = false; }
  };
  clear();
})();
