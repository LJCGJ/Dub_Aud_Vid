/* Dub — frontend sem bundler. Usa window.__TAURI__ (withGlobalTauri). */
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

const WHISPER_LABELS = {
  "tiny.en": "Rascunho (tiny, inglês) — muito rápido",
  "base.en": "Rápida (base, inglês)",
  small: "Equilibrada (small)",
  "medium-q5_0": "Boa, compacta (medium q5)",
  medium: "Boa (medium) — padrão",
  "large-v3-turbo-q5_0": "Muito boa, rápida (large-v3-turbo q5)",
  "large-v3": "Máxima (large-v3) — lenta sem GPU",
};
const VOICE_LABELS = {
  "pt_BR-faber-medium": "Faber — masculina, clara (padrão)",
  "pt_BR-edresson-low": "Edresson — masculina, leve",
  "pt_BR-cadu-medium": "Cadu — masculina",
  "pt_BR-jeff-medium": "Jeff — masculina",
};
const KIND_TITLES = {
  whisper: "Reconhecimento de fala (whisper.cpp)",
  voices: "Vozes masculinas (Piper)",
  kokoro: "Vozes Kokoro (feminina pf_dora, masculinas pm_alex/pm_santa)",
  translate: "Tradução (CTranslate2)",
  separate: "Separação voz/instrumental (MDX-Net)",
  speaker: "Identificação de falantes (WeSpeaker)",
};

let settings = null;
let doctor = null;
let lastResult = null;

// ---------- navegação ----------
function show(view) {
  if (view !== "compare") $("#ab-stop").click();
  else {
    $("main").scrollTop = 0;
    document.dispatchEvent(new Event("ab-project-update"));
  }
  $$(".view").forEach((v) => v.classList.toggle("active", v.id === `view-${view}`));
  $$(".nav-item").forEach((b) => b.classList.toggle("active", b.dataset.view === view));
  if (view === "models") refreshModels();
  if (view === "settings") renderDoctor();
}
$$(".nav-item").forEach((b) => b.addEventListener("click", () => show(b.dataset.view)));
document.addEventListener("click", (e) => {
  const go = e.target.closest("[data-go]");
  if (go) show(go.dataset.go);
  const open = e.target.closest("[data-open]");
  if (open) {
    e.preventDefault();
    invoke("open_path", { path: open.dataset.open }).catch(() => {});
  }
});

// ---------- inicialização ----------
async function init() {
  settings = await invoke("get_settings");
  doctor = await invoke("doctor");
  fillSettingsForm();
  fillSelects();
  renderDeviceChip();
  renderReadiness();
  renderDoctor();
  $("#output-dir").value = settings.output_dir || "";
  $("#decisions").value = settings.decisions === "manual" ? "manual" : "auto";
}

$("#decisions").addEventListener("change", async () => {
  settings.decisions = $("#decisions").value;
  await saveSettings();
});

function renderDeviceChip() {
  const chip = $("#device-chip");
  const gpu = doctor.device !== "CPU";
  const usable = gpu && doctor.gpu_backends.length > 0;
  chip.textContent = usable ? `${doctor.gpu_name || doctor.device}` : `CPU · ${doctor.cpu_threads} threads${gpu ? " (GPU não usada neste build)" : ""}`;
  chip.classList.toggle("gpu", usable);
  chip.title = `Dispositivos: ${doctor.devices.join(", ")}`;
}

function renderReadiness() {
  // Falta um "tipo" inteiro (nenhum whisper, nenhuma voz ou nenhum tradutor)?
  const kinds = ["whisper", "voices", "translate"];
  const missingKinds = kinds.filter((k) => !doctor.models.some((m) => m.kind === k && m.installed));
  const ready = missingKinds.length === 0;
  $("#not-ready").classList.toggle("hidden", ready);
  $("#start").disabled = !ready;
  const badge = $("#models-badge");
  badge.classList.toggle("hidden", ready);
  badge.textContent = missingKinds.length;
}

function fillSelects() {
  const voices = doctor.voices || [];
  const vs = $("#voice");
  vs.innerHTML = "";
  for (const v of voices) {
    const o = document.createElement("option");
    o.value = v.name;
    const mark = v.gender === "feminina" ? "♀ " : v.gender === "masculina" ? "♂ " : "";
    const rec = v.name === "auto" ? " (recomendado)" : "";
    o.textContent = `${mark}${v.name}${rec} — ${v.description}` + (v.installed ? "" : `  (baixar ${v.download_mb} MB na aba Modelos)`);
    o.disabled = !v.installed;
    vs.appendChild(o);
  }
  vs.value = voices.some((v) => v.name === settings.voice && v.installed) ? settings.voice : "auto";

  const ws = $("#whisper");
  ws.innerHTML = "";
  const rec = doctor.recommended || null;
  for (const w of doctor.models.filter((m) => m.kind === "whisper")) {
    const o = document.createElement("option");
    o.value = w.name;
    const isRec = rec && rec.whisper_model.value === w.name;
    o.textContent = (WHISPER_LABELS[w.name] || w.name) + (isRec ? " (recomendado)" : "") + (w.installed ? "" : "  (não baixado)");
    if (isRec) o.title = rec.whisper_model.reason;
    o.disabled = !w.installed;
    ws.appendChild(o);
  }
  const installedW = doctor.models.filter((m) => m.kind === "whisper" && m.installed).map((m) => m.name);
  const recW = rec && installedW.includes(rec.whisper_model.value) ? rec.whisper_model.value : null;
  ws.value = installedW.includes(settings.whisper_model) ? settings.whisper_model : recW || installedW[0] || "";
  fillQuality();
  markRecommended();
}

// Níveis de qualidade, como os de um jogo. O nível escolhe o modelo de
// transcrição e a separação de voz e fundo; mexer nelas à mão vira "Personalizado".
function qualityLevels() {
  return (doctor.recommended && doctor.recommended.quality_levels) || [];
}

function resolvedQuality() {
  const q = settings.quality || "auto";
  if (q !== "auto") return qualityLevels().find((l) => l.id === q) || null;
  const rec = doctor.recommended && doctor.recommended.quality;
  return rec ? qualityLevels().find((l) => l.quality === rec.value) || null : null;
}

function fillQuality() {
  const qs = $("#quality");
  const rec = doctor.recommended && doctor.recommended.quality;
  const recLevel = rec ? qualityLevels().find((l) => l.quality === rec.value) : null;
  qs.innerHTML = "";
  const add = (value, text, title) => {
    const o = document.createElement("option");
    o.value = value;
    o.textContent = text;
    if (title) o.title = title;
    qs.appendChild(o);
  };
  add("auto", recLevel ? `Automático — ${recLevel.label} nesta máquina` : "Automático", rec ? rec.reason : "");
  for (const l of qualityLevels()) {
    const note = l.blocked ? ` (esta máquina não aguenta: ${l.blocked})` : recLevel && recLevel.id === l.id ? " (recomendado)" : "";
    add(l.id, `${l.label} — ${l.summary}${note}`, l.blocked || "");
  }
  add("custom", "Personalizado — as escolhas feitas à mão");
  qs.value = [...qs.options].some((o) => o.value === settings.quality) ? settings.quality : "auto";
  applyQuality();
}

// Leva o nível escolhido para o modelo de transcrição e a separação.
function applyQuality() {
  const hint = $("#quality-hint");
  const level = settings.quality === "custom" ? null : resolvedQuality();
  refreshLevelModels();
  if (!level) {
    hint.textContent = settings.quality === "custom" ? "Usando o modelo de transcrição e a separação escolhidos à mão." : "";
    return;
  }
  const installed = doctor.models.some((m) => m.kind === "whisper" && m.installed && m.name === level.whisper_model);
  settings.separate = level.separate;
  const sep = $("#s-separate");
  if (sep) sep.checked = level.separate;
  if (installed) {
    $("#whisper").value = level.whisper_model;
    settings.whisper_model = level.whisper_model;
  }
  const parts = [level.separate ? "separa voz e fundo" : "sem separar voz e fundo"];
  parts.unshift(`transcrição ${WHISPER_LABELS[level.whisper_model] || level.whisper_model}`);
  let text = `${level.label}: ${parts.join(", ")}.`;
  if (!installed) text += ` O modelo ${level.whisper_model} não está baixado: baixe em Modelos, ou a transcrição usa o que está selecionado.`;
  if (level.blocked) text += ` Atenção: este nível ${level.blocked}; pode ficar lento ou faltar memória.`;
  hint.textContent = text;
}

$("#quality").addEventListener("change", async () => {
  settings.quality = $("#quality").value;
  applyQuality();
  await saveSettings();
});
// Trocar o modelo à mão sai do nível: passa a valer a escolha do usuário.
$("#whisper").addEventListener("change", async () => {
  const level = resolvedQuality();
  if (settings.quality !== "custom" && (!level || level.whisper_model !== $("#whisper").value)) {
    settings.quality = "custom";
    $("#quality").value = "custom";
    applyQuality();
  }
  settings.whisper_model = $("#whisper").value;
  await saveSettings();
});

// "(recomendado)" nos seletores de processamento, calculado pelo hardware desta máquina.
function markRecommended() {
  const rec = doctor.recommended;
  if (!rec) return;
  const mark = (sel, value, reason) => {
    for (const o of $(sel).options) {
      o.textContent = o.textContent.replace(/ \(recomendado\)$/, "");
      if (o.value === value) {
        o.textContent += " (recomendado)";
        o.title = reason;
      }
    }
  };
  mark("#s-device", rec.device.value, rec.device.reason);
  mark("#s-perf", rec.performance.value, rec.performance.reason);
  const hint = $("#rec-hint");
  if (hint) {
    hint.textContent = `Recomendado para esta máquina: ${rec.device.reason}; ${rec.performance.reason}; whisper ${rec.whisper_model.value} (${rec.whisper_model.reason}).`;
  }
}

// ---------- dublar ----------
$("#pick-video").addEventListener("click", async () => {
  const p = await invoke("pick_video");
  if (p) $("#source").value = p;
});
$("#pick-folder").addEventListener("click", async () => {
  const p = await invoke("pick_folder");
  if (p) {
    $("#output-dir").value = p;
    settings.output_dir = p;
    saveSettings();
  }
});
$("#output-dir").addEventListener("change", () => {
  settings.output_dir = $("#output-dir").value.trim() || null;
  saveSettings();
});

// arrastar e soltar (Tauri entrega paths via evento de drag-drop)
listen("tauri://drag-enter", () => document.body.classList.add("dragging"));
listen("tauri://drag-leave", () => document.body.classList.remove("dragging"));
listen("tauri://drag-drop", (ev) => {
  document.body.classList.remove("dragging");
  const paths = ev.payload?.paths || [];
  if (paths.length) {
    $("#source").value = paths[0];
    show("dub");
  }
});

$("#start").addEventListener("click", async () => {
  const source = $("#source").value.trim();
  if (!source) {
    $("#source").focus();
    return;
  }
  settings.voice = $("#voice").value || settings.voice;
  settings.whisper_model = $("#whisper").value || settings.whisper_model;
  await saveSettings();

  resetProgress();
  $("#form-card").classList.add("hidden");
  $("#result-card").classList.add("hidden");
  $("#error-card").classList.add("hidden");
  $("#progress-card").classList.remove("hidden");
  $("#job-title").textContent = source.startsWith("http") ? "Baixando vídeo…" : fileName(source);
  startJobTimer();
  try {
    await invoke("start_dub", {
      args: { source, voice: settings.voice, whisper_model: settings.whisper_model, output_dir: settings.output_dir || null },
    });
  } catch (e) {
    showError(String(e));
  }
});

$("#cancel").addEventListener("click", () => invoke("cancel_dub").catch(() => {}));
$("#new-job").addEventListener("click", backToForm);
$("#error-back").addEventListener("click", backToForm);
$("#open-video").addEventListener("click", () => lastResult && invoke("open_path", { path: lastResult.video }));
$("#reveal-video").addEventListener("click", () => lastResult && invoke("reveal_path", { path: lastResult.video }));
$("#open-srt").addEventListener("click", () => lastResult && invoke("open_path", { path: lastResult.srt }));

function backToForm() {
  stopJobTimer();
  $("#project-card").classList.add("hidden");
  $("#progress-card").classList.add("hidden");
  $("#result-card").classList.add("hidden");
  $("#error-card").classList.add("hidden");
  $("#form-card").classList.remove("hidden");
}

function resetProgress() {
  stageStarts.clear();
  stageEnds.clear();
  $("#cancel").classList.remove("hidden");
  $$("#stages li").forEach((li) => {
    li.className = "";
    li.querySelector(".pct").textContent = "";
    li.querySelector(".bar i").style.width = "0%";
  });
  // etapas opcionais só aparecem se estiverem ligadas
  $("#stages li[data-stage=separate]").classList.toggle("skipped", !settings.separate);
  $("#stages li[data-stage=diarize]").classList.toggle("skipped", !settings.diarize);
  $("#engine-list").innerHTML = "";
  $("#job-status").textContent = "iniciando";
}

let jobTimer = null;
let jobStarted = 0;
const stageStarts = new Map();
const stageEnds = new Map();

function formatElapsed(ms) {
  const seconds = Math.floor(ms / 1000);
  const pad = (n) => String(n).padStart(2, "0");
  const h = Math.floor(seconds / 3600);
  const mmss = `${pad(Math.floor(seconds / 60) % 60)}:${pad(seconds % 60)}`;
  return h ? `${h}:${mmss}` : mmss;
}

function updateJobElapsed() {
  $("#job-elapsed").textContent = `Decorrido: ${formatElapsed(performance.now() - jobStarted)}`;
}

function startJobTimer() {
  stopJobTimer();
  jobStarted = performance.now();
  updateJobElapsed();
  jobTimer = setInterval(updateJobElapsed, 1000);
}

function stopJobTimer() {
  if (jobTimer === null) return;
  clearInterval(jobTimer);
  jobTimer = null;
  updateJobElapsed();
}

function finishStage(stage, now) {
  if (!stageStarts.has(stage) || stageEnds.has(stage)) return;
  stageEnds.set(stage, now);
  const li = $(`#stages li[data-stage=${stage}]`);
  if (li.classList.contains("skipped")) return;
  li.className = "done";
  li.querySelector(".pct").textContent = formatElapsed(now - stageStarts.get(stage));
}

function roleLabel(r) {
  return { transcribe: "transcrição", translate: "tradução", synthesize: "voz", separate: "separação" }[r] || r;
}
function deviceLabel(d) {
  return { cuda: "GPU (CUDA)", directml: "GPU (DirectML)", vulkan: "GPU (Vulkan)", metal: "GPU (Metal)", cpu: "CPU" }[d] || d;
}
const STAGE_ORDER = ["separate", "transcribe", "diarize", "translate", "synthesize", "fit", "mix"];

listen("job-event", (ev) => {
  const e = ev.payload;
  switch (e.type) {
    case "status":
      $("#job-status").textContent = e.message + "…";
      break;
    case "device": {
      const ram = e.ram_free_mb ? ` · ${(e.ram_free_mb / 1024).toFixed(1)} GB de RAM livre` : "";
      const plan = (e.plan || [])
        .map((p) => `<li><strong>${roleLabel(p.role)}</strong> → ${deviceLabel(p.device)} <span class="muted">${p.reason}</span></li>`)
        .join("");
      $("#engine-list").innerHTML =
        `<li class="muted">${e.gpu_name || "sem GPU detectada"}${ram} · modo ${e.mode}</li>` + plan;
      break;
    }
    case "opened":
      $("#job-title").textContent = e.title;
      break;
    case "engines":
      $("#engine-list").innerHTML += e.engines
        .map((x) => `<li><strong>${x.role}</strong>: ${x.name} [${x.model}] em ${x.device} <span class="${x.native ? "native" : ""}">${x.native ? "nativa" : "python"}</span></li>`)
        .join("");
      break;
    case "progress": {
      const p = e; // {stage, done, total, message}
      if (p.stage === "done") break;
      const li = $(`#stages li[data-stage=${p.stage}]`);
      if (!li) break;
      const now = performance.now();
      // Tradução e síntese rodam em paralelo. A síntese recebe o primeiro
      // bloco após o primeiro progresso da tradução; ambas terminam por conta própria.
      if (!stageStarts.has(p.stage)) {
        const start = p.stage === "translate" ? Math.max(jobStarted, ...stageEnds.values()) : now;
        stageStarts.set(p.stage, start);
      }
      if (p.stage === "translate" && !stageStarts.has("synthesize")) stageStarts.set("synthesize", now);
      if (li.classList.contains("skipped")) {
        if (p.total && p.done >= p.total) finishStage(p.stage, now);
        break;
      }
      // A transcrição pode enviar avisos mesmo depois de concluída.
      $("#job-status").textContent = li.querySelector(".name").textContent.toLowerCase() + (p.message ? " — " + p.message : "");
      if (stageEnds.has(p.stage)) break;
      const pct = p.total ? Math.min(100, Math.round((100 * p.done) / p.total)) : 0;
      li.classList.add("active");
      li.querySelector(".bar i").style.width = pct + "%";
      li.querySelector(".pct").textContent = p.total > 1 ? `${p.done}/${p.total}` : pct === 100 ? "ok" : "";
      // A mixagem inclui a montagem do vídeo final, que termina no evento done.
      if (p.stage !== "mix" && p.total && p.done >= p.total) finishStage(p.stage, now);
      break;
    }
    case "done":
      showResult(e);
      break;
    case "error":
      showError(e.message);
      break;
  }
});

// ---------- modo Manual: perguntas depois da dublagem ----------
// Verdadeiro enquanto roda a redublagem pedida pelas respostas: ao terminar,
// ela não pergunta de novo o que a pessoa deixou para o Dub decidir.
let answersRedub = false;

async function askDoubts(dir, fromButton) {
  const st = $("#project-status");
  let view;
  try {
    view = await invoke("project_doubts", { dir });
  } catch (e) {
    if (fromButton) { st.textContent = String(e); st.classList.remove("hidden"); }
    return;
  }
  if (!view.doubts.length) {
    if (fromButton) { st.textContent = "Nenhuma dúvida pendente neste vídeo."; st.classList.remove("hidden"); }
    return;
  }
  $("#result-doubts").classList.add("hidden");
  doubtsDialog($("#doubts-overlay"), {
    doubts: view.doubts,
    answer: (doubt, choice) => invoke("project_answer", { dir, doubt, choice }),
    clip: async (c) => {
      const start = Math.max(0, c.start - 0.05);
      // O núcleo entrega até 60 s por pedido; uma frase mais longa toca o começo.
      const duration = Math.min(60, c.end + 0.05 - start);
      const bytes = await invoke("comparison_pcm", { path: view.audio, track: 0, start, duration });
      return Float32Array.from(new Int16Array(bytes), (x) => x / 32768);
    },
    done: async ({ answered, changed }) => {
      await loadProject(dir, fromButton && !lastResult);
      if (changed > 0 && project) {
        answersRedub = true;
        startRedub(null);
      } else if (answered > 0) {
        st.textContent = "Respostas gravadas. Nenhuma mudou a dublagem: o vídeo continua como está.";
        st.classList.remove("hidden");
      }
    },
  });
}

$("#project-ask").addEventListener("click", () => project && askDoubts(project.dir, true));

// O aviso no resultado: quantas dúvidas ficaram, ou que não ficou nenhuma
// (sem ele, o silêncio parece que o modo não funcionou).
function showDoubtsNotice(dir) {
  const n = project ? project.doubts : 0;
  const box = $("#result-doubts"), button = $("#result-doubts-open");
  box.classList.remove("hidden");
  box.classList.toggle("warn", n > 0);
  button.classList.toggle("hidden", n === 0);
  if (n > 0) {
    $("#result-doubts-text").textContent =
      n === 1 ? "O vídeo está pronto, mas o Dub ficou em dúvida em 1 trecho. Quer ouvir e corrigir?" : `O vídeo está pronto, mas o Dub ficou em dúvida em ${n} trechos. Quer ouvir e corrigir?`;
    button.textContent = n === 1 ? "Revisar 1 dúvida" : `Revisar ${n} dúvidas`;
    button.onclick = () => askDoubts(dir, false);
  } else {
    $("#result-doubts-text").textContent = "Nenhuma dúvida neste vídeo: o Dub teve certeza em todas as decisões.";
  }
}

function showResult(r) {
  stopJobTimer();
  lastResult = r;
  // No modo "Me perguntar no final" o resultado avisa das dúvidas com um
  // botão. A caixa não abre sozinha: quem deixou o computador dublando volta
  // e encontra o vídeo pronto, não uma janela por cima dele.
  const askNow = settings.decisions === "manual" && !answersRedub;
  answersRedub = false;
  $("#result-doubts").classList.add("hidden");
  const now = performance.now();
  STAGE_ORDER.forEach((stage) => {
    finishStage(stage, now);
    if (!stageStarts.has(stage)) $(`#stages li[data-stage=${stage}]`).classList.add("skipped");
  });
  $("#job-status").textContent = "concluído";
  $("#cancel").classList.add("hidden");
  // Deixa os tempos das etapas disponíveis também depois da conclusão.
  $("#progress-card").before($("#result-card"));
  $("#result-card").classList.remove("hidden");
  const m = Math.floor(r.elapsed_secs / 60), s = r.elapsed_secs % 60;
  $("#result-summary").textContent = `${r.title} · ${r.segments.length} falas · ${m}m${String(s).padStart(2, "0")}s`;
  $("#result-path").textContent = r.video;
  const warn = $("#result-warn");
  const notes = [];
  if (r.sung_segments > 0) {
    notes.push(`${r.sung_segments} trecho(s) são canto: a voz original foi mantida e a tradução está só na legenda. Para dublar tudo mesmo assim, mude "Tipo de conteúdo" para Fala em Configurações.`);
  }
  if (r.transcript_source === "legenda") {
    notes.push("O texto original veio da legenda do vídeo, não da transcrição por áudio.");
  }
  if (r.rushed_segments > 0) {
    notes.push(`${r.rushed_segments} fala(s) ficaram aceleradas acima de 1,25× porque a tradução é bem mais longa que o original. Se soar corrido, aumente a "aceleração máxima" em Configurações ou use uma voz mais lenta.`);
  }
  notes.push('O vídeo leva nos metadados o aviso de que a dublagem foi gerada por IA. Ao publicar, marque também "conteúdo alterado ou sintético" na plataforma.');
  if ((r.unrecognized_speech || []).length > 0) {
    const at = r.unrecognized_speech.map(([a]) => `${Math.floor(a / 60)}:${String(Math.floor(a % 60)).padStart(2, "0")}`).join(", ");
    notes.push(`Há voz, mas quase nenhum texto foi reconhecido em ${at}: essa fala pode ter ficado sem dublagem.`);
  }
  if (r.reused_segments > 0) {
    notes.push(`${r.synthesized_segments} fala(s) gerada(s) de novo e ${r.reused_segments} reaproveitada(s), porque nada mudou nelas.`);
  }
  const doubtful = r.segments.filter((x) => x.speaker_status && x.speaker_status !== "confirmed").length;
  if (doubtful > 0) {
    notes.push(`${doubtful} fala(s) ficaram sem certeza do personagem: confira em "Personagens e falas".`);
  }
  loadProject(r.work_dir, false).then(() => askNow && showDoubtsNotice(r.work_dir));
  if (notes.length) {
    warn.textContent = notes.join(" ");
    warn.classList.remove("hidden");
  } else warn.classList.add("hidden");
}

// ---------- projeto: personagens, falas e redublagem ----------
let project = null;
let projectDirty = false;

const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const clock = (t) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, "0")}`;

async function loadProject(dir, standalone) {
  try {
    project = await invoke("project_open", { dir });
    projectScores = {};
  } catch (e) {
    project = null;
    $("#project-card").classList.add("hidden");
    if (standalone) showError(String(e));
    return;
  }
  projectDirty = project.pending || project.lines.some(l => l.pending_audio);
  // O botão diz quantas dúvidas há; sem nenhuma, fica apagado.
  const ask = $("#project-ask");
  ask.disabled = !project.doubts;
  ask.textContent = project.doubts ? `Responder dúvidas (${project.doubts})` : "Sem dúvidas pendentes";
  $("#project-close").classList.toggle("hidden", !standalone);
  renderProject();
  $("#project-card").classList.remove("hidden");
}

function characterOptions(selected) {
  return project.characters
    .map((c) => `<option value="${esc(c.character_id)}" ${c.character_id === selected ? "selected" : ""}>${esc(c.name)}</option>`)
    .join("");
}

function lineRow(l, review) {
  const sim = l.similarity != null ? `semelhança ${l.similarity.toFixed(2)}` : "curta demais para medir";
  const who = l.singing
    ? `<span class="muted">♪ canto (voz original)</span>`
    : `<select data-line-character="${esc(l.segment_id)}">${characterOptions(l.character_id)}</select>`;
  const compare = project.output
    ? `<button class="btn small" data-compare="${esc(l.segment_id)}">Comparar</button> `
    : "";
  const extra = review
    ? `<button class="btn small" data-line-confirm="${esc(l.segment_id)}" title="${esc(sim)}">Está certo</button>`
    : `<span class="muted">${l.needs_review ? "⚠" : ""}</span>`;
  return `<div class="line ${l.needs_review ? "review" : ""}">
    <div class="when">${clock(l.start)}<small>fala ${l.number}</small></div>
    <input type="text" value="${esc(l.text)}" data-line-text="${esc(l.segment_id)}" ${l.singing ? "disabled" : ""} spellcheck="false" />
    ${who}${extra}
    <div class="src">${compare}${esc(l.source)}${review ? " · " + esc(sim) : ""}</div>
  </div>`;
}

// Notas de semelhança por personagem (character_id → nota), da última medição.
// Valem para a última exportação: uma redublagem ou a troca de projeto as apaga.
let projectScores = {};

function scoreCell(s) {
  if (!s) return '<span class="muted">—</span>';
  if (s.closeness == null) return `<span class="muted" title="${esc(s.note || "")}">sem medida</span>`;
  const tip = `Nota ${s.similarity.toFixed(2)} entre o piso ${(s.floor ?? 0).toFixed(2)} (voz de outra pessoa) e o teto ${s.ceiling.toFixed(2)} (a original contra ela mesma), em ${s.lines} de ${s.total_lines} falas.`;
  return `<span title="${esc(tip)}">${Math.round(s.closeness * 100)}% do caminho até a original</span>`;
}

function renderProject() {
  document.dispatchEvent(new Event("ab-project-update"));
  const p = project;
  $("#project-title").textContent = `${p.title} · ${p.lines.length} falas · ${p.dir}`;
  const voices = (sel) =>
    (sel && !p.voices.some((v) => v.name === sel) ? `<option value="${esc(sel)}" selected>${esc(sel)} (não instalada)</option>` : "") +
    p.voices.map((v) => `<option value="${esc(v.name)}" ${v.name === sel ? "selected" : ""}>${esc(v.name)} ${v.female ? "♀" : "♂"}</option>`).join("");
  $("#project-cast").innerHTML = p.characters
    .map(
      (c) => `<tr>
      <td><input type="text" value="${esc(c.name)}" data-character-name="${esc(c.character_id)}" spellcheck="false" /></td>
      <td><select data-character-voice="${esc(c.character_id)}">${c.voice_id ? "" : '<option value="" selected>(a dublagem escolhe)</option>'}${voices(c.voice_id)}</select></td>
      <td class="num">${c.lines} · ${c.seconds.toFixed(0)}s</td>
      <td>${c.needs_review ? `<span class="tag-warn">⚠ ${c.needs_review} para revisar</span>` : '<span class="tag-ok">✓ confirmado</span>'}</td>
      <td class="num">${scoreCell(projectScores[c.character_id])}</td>
    </tr>`
    )
    .join("");
  const review = p.lines.filter((l) => l.needs_review);
  $("#project-review-box").classList.toggle("hidden", review.length === 0);
  $("#project-review").innerHTML = review.map((l) => lineRow(l, true)).join("");
  $("#project-lines").innerHTML = p.lines.map((l) => lineRow(l, false)).join("");
  const st = $("#project-status");
  st.classList.toggle("hidden", !projectDirty);
  if (projectDirty) st.textContent = "Há alterações que mudam o áudio. Clique em Redublar: só as falas afetadas são geradas de novo.";
}

$("#project-score").addEventListener("click", async () => {
  if (!project) return;
  const btn = $("#project-score");
  const st = $("#project-status");
  btn.disabled = true;
  btn.textContent = "Medindo…";
  try {
    const scores = await invoke("character_scores", { dir: project.dir });
    projectScores = Object.fromEntries(scores.map((s) => [s.character_id, s]));
    renderProject();
    if (projectDirty) {
      st.textContent = "A medida vale para a última exportação; as alterações ainda não redubladas não entram nela.";
      st.classList.remove("hidden");
    }
  } catch (e) {
    st.textContent = String(e);
    st.classList.remove("hidden");
  } finally {
    btn.disabled = false;
    btn.textContent = "Medir semelhança";
  }
});

// Ondas do ator e da dublagem. O botão abre e fecha; ao abrir, mede de novo.
$("#project-wave").addEventListener("click", async () => {
  if (!project) return;
  const btn = $("#project-wave"), box = $("#project-wave-box"), st = $("#project-status");
  if (!box.classList.contains("hidden")) {
    box.classList.add("hidden");
    btn.textContent = "Ver ondas";
    return;
  }
  btn.disabled = true;
  btn.textContent = "Desenhando…";
  try {
    const wave = await invoke("project_wave", { dir: project.dir });
    box.classList.remove("hidden");
    waveView($("#project-wave-view"), wave);
    btn.textContent = "Esconder ondas";
    if (projectDirty) {
      st.textContent = "As ondas mostram a última exportação; as alterações ainda não redubladas não entram nelas.";
      st.classList.remove("hidden");
    }
  } catch (e) {
    st.textContent = String(e);
    st.classList.remove("hidden");
    btn.textContent = "Ver ondas";
  } finally {
    btn.disabled = false;
  }
});

async function editProject(edit, changesAudio) {
  if (!project) return;
  try {
    project = await invoke("project_edit", { dir: project.dir, edit });
    if (changesAudio) projectDirty = true;
  } catch (e) {
    const st = $("#project-status");
    st.textContent = String(e);
    st.classList.remove("hidden");
    project = await invoke("project_open", { dir: project.dir }).catch(() => project);
    renderProject();
    st.textContent = String(e);
    st.classList.remove("hidden");
    return;
  }
  renderProject();
}

$("#project-card").addEventListener("change", (ev) => {
  const d = ev.target.dataset;
  const v = ev.target.value;
  if (d.characterName) editProject({ op: "rename", character: d.characterName, name: v }, false);
  else if (d.characterVoice && v) editProject({ op: "voice", character: d.characterVoice, voice: v }, true);
  else if (d.lineCharacter) editProject({ op: "assign", line: d.lineCharacter, character: v }, true);
  else if (d.lineText) editProject({ op: "text", line: d.lineText, text: v }, true);
});
$("#project-card").addEventListener("click", (ev) => {
  const d = ev.target.dataset;
  if (d.lineConfirm) editProject({ op: "confirm", line: d.lineConfirm }, false);
});
$("#project-add").addEventListener("click", () =>
  editProject({ op: "add", name: `Personagem ${project.characters.length + 1}`, voice: null }, false)
);
$("#project-close").addEventListener("click", () => {
  $("#project-card").classList.add("hidden");
  backToForm();
});
$("#open-project").addEventListener("click", async () => {
  const dir = await invoke("pick_folder");
  if (!dir) return;
  $("#form-card").classList.add("hidden");
  $("#result-card").classList.add("hidden");
  $("#error-card").classList.add("hidden");
  await loadProject(dir, true);
});
$("#project-redub").addEventListener("click", () => startRedub(null));

async function startRedub(change) {
  if (!project) return;
  resetProgress();
  // A redublagem parte das falas guardadas: só voz, ajuste e mixagem.
  ["separate", "transcribe", "diarize", "translate"].forEach((s) => $(`#stages li[data-stage=${s}]`)?.classList.add("skipped"));
  $("#result-card").classList.add("hidden");
  $("#error-card").classList.add("hidden");
  $("#project-card").classList.add("hidden");
  $("#progress-card").classList.remove("hidden");
  $("#job-title").textContent = project.title;
  startJobTimer();
  try {
    await invoke("project_redub", { dir: project.dir, change });
  } catch (e) {
    showError(String(e));
  }
}

function showError(msg) {
  stopJobTimer();
  $("#progress-card").classList.add("hidden");
  $("#error-card").classList.remove("hidden");
  $("#error-text").textContent = humanizeError(msg);
}

function humanizeError(msg) {
  if (/cancelado/i.test(msg)) return "Dublagem cancelada.";
  if (/yt-dlp/i.test(msg) && /não encontrad/i.test(msg)) return "Para baixar do YouTube é preciso o yt-dlp. Instale com `pip install yt-dlp` ou use um arquivo local.\n\n" + msg;
  if (/modelo .* não encontrado|não encontrado em/i.test(msg)) return "Um modelo necessário não está instalado. Vá em Modelos e baixe os modelos do nível escolhido.\n\n" + msg;
  return msg;
}

// ---------- modelos ----------
let downloading = false;
let levelModelsRequest = 0;

async function refreshLevelModels() {
  const request = ++levelModelsRequest;
  const button = $("#dl-defaults");
  const level = resolvedQuality();
  button.disabled = true;
  if (!level) {
    button.textContent = "Escolha os modelos na lista abaixo";
    return;
  }
  button.textContent = `Consultando modelos do nível ${level.label}…`;
  try {
    const models = await invoke("level_models", { quality: level.id });
    if (request !== levelModelsRequest) return;
    const missing = models.filter((m) => !m.installed);
    const size = missing.reduce((sum, m) => sum + m.size_mb, 0);
    button.textContent = missing.length
      ? `Baixar modelos do nível ${level.label} (~${size} MB)`
      : `Modelos do nível ${level.label} instalados`;
    button.disabled = downloading || missing.length === 0;
  } catch (e) {
    if (request !== levelModelsRequest) return;
    button.textContent = `Não foi possível consultar o nível ${level.label}`;
    $("#dl-status").textContent = String(e);
  }
}

async function refreshModels() {
  doctor = await invoke("doctor");
  renderReadiness();
  fillSelects();
  const list = $("#models-list");
  list.innerHTML = "";
  const inst = doctor.models.find((m) => m.installed && m.path);
  $("#models-path").textContent = inst ? inst.path.replace(/[\\/][^\\/]+[\\/][^\\/]+$/, "") : "~/.cache/dub";
  for (const kind of ["whisper", "translate", "voices", "kokoro", "separate", "speaker"]) {
    const g = document.createElement("div");
    g.className = "model-group";
    g.innerHTML = `<h2>${KIND_TITLES[kind]}</h2>`;
    for (const m of doctor.models.filter((x) => x.kind === kind)) {
      const row = document.createElement("div");
      row.className = "model";
      row.innerHTML = `
        <span class="st ${m.installed ? "ok" : ""}">${m.installed ? "✓" : ""}</span>
        <span class="name">${m.name}${m.default ? " <em class='tag'>padrão</em>" : ""}<small>${m.description}</small></span>
        <span class="size">${m.size_mb} MB</span>
        <button class="btn small" data-dl="${m.name}" ${m.installed || downloading ? "disabled" : ""}>${m.installed ? "Instalado" : "Baixar"}</button>`;
      g.appendChild(row);
    }
    list.appendChild(g);
  }
}
$("#refresh-models").addEventListener("click", refreshModels);
$("#dl-defaults").addEventListener("click", () => {
  const level = resolvedQuality();
  if (level) download([], level.id);
});
$("#models-list").addEventListener("click", (e) => {
  const b = e.target.closest("[data-dl]");
  if (b) download([b.dataset.dl]);
});

async function download(names, quality = null) {
  if (downloading) return;
  downloading = true;
  $("#dl-status").textContent = "preparando download…";
  $("#dl-progress").classList.remove("hidden");
  $("#dl-bar").style.width = "0%";
  $$("[data-dl]").forEach((b) => (b.disabled = true));
  $("#dl-defaults").disabled = true;
  try {
    await invoke("download_models", { names, quality });
  } catch (e) {
    downloading = false;
    $("#dl-status").textContent = String(e);
    $("#dl-progress").classList.add("hidden");
    refreshModels();
  }
}
listen("models-progress", (ev) => {
  const p = ev.payload;
  $("#dl-file").textContent = `${p.name} — ${p.file}`;
  const mb = (n) => (n / 1048576).toFixed(0) + " MB";
  $("#dl-bytes").textContent = p.total ? `${mb(p.downloaded)} / ${mb(p.total)}` : mb(p.downloaded);
  $("#dl-bar").style.width = p.total ? Math.round((100 * p.downloaded) / p.total) + "%" : "30%";
  $("#dl-status").textContent = "baixando…";
});
listen("models-done", (ev) => {
  downloading = false;
  const d = ev.payload;
  $("#dl-status").textContent = d.ok ? "✓ " + d.message : "⚠ " + d.message;
  $("#dl-progress").classList.add("hidden");
  refreshModels();
});

// ---------- configurações ----------
function fillSettingsForm() {
  $("#s-keep-original").checked = settings.keep_original_audio;
  $("#s-subtitles").checked = settings.embed_subtitles;
  $("#s-open-done").checked = settings.open_when_done;
  $("#s-bg").value = settings.background_gain;
  $("#s-speed").value = settings.max_speed;
  $("#s-content").value = settings.content || "speech";
  $("#s-online-subs").checked = settings.online_subtitles !== false;
  $("#s-from").value = settings.source_lang ?? "en";
  $("#s-to").value = settings.target_lang;
  $("#s-cpu").checked = settings.force_cpu;
  $("#s-perf").value = settings.performance || "balanced";
  $("#s-device").value = settings.device_mode || "auto";
  $("#s-separate").checked = settings.separate;
  $("#s-diarize").checked = settings.diarize;
  updateOutputs();
}
function updateOutputs() {
  $("#s-bg-out").value = Math.round($("#s-bg").value * 100) + "%";
  $("#s-speed-out").value = Number($("#s-speed").value).toFixed(2) + "×";
}
function readSettingsForm() {
  settings.keep_original_audio = $("#s-keep-original").checked;
  settings.embed_subtitles = $("#s-subtitles").checked;
  settings.open_when_done = $("#s-open-done").checked;
  settings.background_gain = Number($("#s-bg").value);
  settings.max_speed = Number($("#s-speed").value);
  settings.content = $("#s-content").value;
  settings.online_subtitles = $("#s-online-subs").checked;
  settings.source_lang = $("#s-from").value;
  settings.target_lang = $("#s-to").value;
  settings.force_cpu = $("#s-cpu").checked;
  settings.performance = $("#s-perf").value;
  settings.device_mode = $("#s-device").value;
  settings.separate = $("#s-separate").checked;
  // Mexer na separação à mão sai do nível de qualidade.
  const level = settings.quality === "custom" ? null : resolvedQuality();
  if (level && level.separate !== settings.separate) {
    settings.quality = "custom";
    $("#quality").value = "custom";
    applyQuality();
  }
  settings.diarize = $("#s-diarize").checked;
}
$("#view-settings").addEventListener("input", () => {
  updateOutputs();
  readSettingsForm();
  saveSettingsDebounced();
});
let saveTimer = null;
function saveSettingsDebounced() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(saveSettings, 300);
}
async function saveSettings() {
  try {
    await invoke("save_settings", { settings });
  } catch (e) {
    console.error("save_settings", e);
  }
}

function renderDoctor() {
  if (!doctor) return;
  const el = $("#doctor");
  const row = (t) => `<div class="doc-row"><span class="${t.ok ? "ok" : "bad"}">${t.ok ? "✓" : "✕"}</span><span>${t.name}</span><span class="detail">${t.detail}</span></div>`;
  el.innerHTML =
    `<div class="doc-title">Hardware</div>
     <div class="doc-row"><span class="ok">✓</span><span>dispositivo</span><span class="detail">${doctor.device}${doctor.gpu_name ? " · " + doctor.gpu_name : ""}${doctor.gpu_vram_mb ? " · " + Math.round(doctor.gpu_vram_mb / 1024) + " GB VRAM" : ""} · ${doctor.cpu_threads} threads · disponíveis: ${doctor.devices.join(", ")}</span></div>
     <div class="doc-row"><span class="${doctor.gpu_backends.length ? "ok" : ""}">${doctor.gpu_backends.length ? "✓" : "–"}</span><span>GPU neste build</span><span class="detail">${doctor.gpu_backends.length ? doctor.gpu_backends.join(", ") : "nenhum backend de GPU compilado — tudo roda em CPU"}</span></div>
     <div class="doc-title">Ferramentas</div>${doctor.tools.map(row).join("")}
     <div class="doc-title">Engines nativas</div>${doctor.native.map(row).join("")}
     <div class="ready ${doctor.ready_native ? "yes" : "no"}">${doctor.ready_native ? "Pronto para dublar sem Python." : "Ainda falta algo para o fluxo 100% nativo — veja os itens acima e a aba Modelos."}</div>`;
}
$("#refresh-doctor").addEventListener("click", async () => {
  doctor = await invoke("doctor");
  renderDoctor();
  renderDeviceChip();
  renderReadiness();
});

function fileName(p) {
  return p.split(/[\\/]/).pop();
}

init().catch((e) => {
  console.error(e);
  $("#job-status") && ($("#job-status").textContent = String(e));
});
