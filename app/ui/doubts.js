"use strict";

// Modo Manual: a caixa que pergunta o que o Dub decidiu sem ter certeza.
//
// As perguntas e o efeito de cada resposta vêm do núcleo
// (dub_runtime::doubts), o mesmo que a CLI usa. Aqui fica só a conversa:
// mostrar uma pergunta por vez, tocar os trechos e mandar a resposta.
//
// doubtsDialog(overlay, { doubts, answer, clip, done })
//   doubts  lista devolvida por project_doubts
//   answer  (id, escolha) => Promise<{ changed, doubts }>
//   clip    ({ start, end }) => Promise<Float32Array> a 48 kHz
//   done    ({ answered, changed, skipped }) => void, ao fechar

const DOUBT_BADGE = { speaker: "De quem é a fala", gender: "Voz de homem ou de mulher", repeat: "Fala repetida" };

// As perguntas que ainda valem, na ordem em que foram mostradas ao abrir.
// Uma resposta pode desfazer outra pergunta (tirar uma fala repetida desfaz
// "de quem é esta fala").
function nextDoubt(queue, current) {
  for (const id of queue) {
    const found = current.find((d) => d.id === id);
    if (found) return found;
  }
  return null;
}

function doubtClock(t) {
  return Math.floor(t / 60) + ":" + String(Math.floor(t % 60)).padStart(2, "0");
}

function doubtsDialog(overlay, { doubts, answer, clip, done }) {
  const doc = overlay.ownerDocument;
  const el = (tag, cls, text) => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  let queue = doubts.map((d) => d.id);
  const seen = new Set(queue);
  let current = doubts;
  let answered = 0, changed = 0, busy = false;
  let context = null, source = null, playingButton = null;

  function stop() {
    if (source) {
      source.onended = null;
      try { source.stop(); } catch { /* já parou */ }
      source.disconnect();
      source = null;
    }
    if (playingButton) {
      playingButton.textContent = "▶ Ouvir";
      playingButton = null;
    }
  }

  async function play(button, c, status) {
    const again = playingButton === button;
    stop();
    if (again) return;
    button.disabled = true;
    status.textContent = "";
    try {
      const samples = await clip(c);
      context ??= new AudioContext();
      await context.resume();
      const buffer = context.createBuffer(1, samples.length, 48000);
      buffer.copyToChannel(samples, 0);
      source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      source.onended = stop;
      source.start();
      playingButton = button;
      button.textContent = "■ Parar";
    } catch (e) {
      status.textContent = "Não foi possível tocar este trecho: " + e;
    } finally {
      button.disabled = false;
    }
  }

  function close(skipped) {
    stop();
    overlay.classList.add("hidden");
    overlay.textContent = "";
    done({ answered, changed, skipped });
  }

  function render() {
    stop();
    const d = nextDoubt(queue, current);
    if (!d) return close(false);
    overlay.textContent = "";
    const box = el("div", "doubt-box");
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-modal", "true");

    const head = el("div", "doubt-head");
    // Só as perguntas que ainda valem entram na contagem.
    const left = queue.filter((id) => current.some((x) => x.id === id)).length;
    head.append(el("span", "muted", `Pergunta ${answered + 1} de ${answered + left} · ${doubtClock(d.at)}`), el("span", "badge warn", DOUBT_BADGE[d.kind] || "Sem certeza"));
    const title = el("h2", "", d.question);
    title.id = "doubt-title";
    box.setAttribute("aria-labelledby", "doubt-title");
    const status = el("p", "doubt-status");
    status.setAttribute("aria-live", "polite");
    box.append(head, title, el("p", "muted", d.detail));
    if (d.context) box.append(el("p", "doubt-context", d.context));

    const clips = el("div", "doubt-clips");
    for (const c of d.clips) {
      const row = el("div", "doubt-clip");
      const button = el("button", "btn small", "▶ Ouvir");
      button.setAttribute("aria-label", "Ouvir: " + c.label);
      button.onclick = () => play(button, c, status);
      const text = el("div");
      text.append(el("strong", "", c.label), el("span", "muted", `"${c.text}"`));
      row.append(button, text);
      clips.append(row);
    }
    box.append(clips, status);

    const choices = el("div", "doubt-choices");
    for (const c of d.choices) {
      const guess = c.id === d.guess;
      const button = el("button", guess ? "btn guess" : "btn", guess ? c.label + "  (escolha atual)" : c.label);
      button.onclick = async () => {
        if (busy) return;
        busy = true;
        choices.querySelectorAll("button").forEach((b) => (b.disabled = true));
        try {
          const result = await answer(d.id, c.id);
          answered += 1;
          if (result.changed) changed += 1;
          current = result.doubts;
          queue = queue.filter((id) => id !== d.id);
          // Uma resposta também pode criar uma pergunta nova: entra no fim.
          for (const fresh of current) {
            if (!seen.has(fresh.id)) {
              seen.add(fresh.id);
              queue.push(fresh.id);
            }
          }
          busy = false;
          render();
        } catch (e) {
          busy = false;
          status.textContent = String(e);
          choices.querySelectorAll("button").forEach((b) => (b.disabled = false));
        }
      };
      choices.append(button);
    }
    box.append(choices);

    const foot = el("div", "doubt-foot");
    const rest = el("button", "btn ghost small", "Deixar o Dub decidir o resto");
    rest.onclick = () => !busy && close(true);
    foot.append(el("span", "muted", "Fechar mantém as escolhas do Dub."), rest);
    box.append(foot);

    overlay.append(box);
    overlay.classList.remove("hidden");
    choices.querySelector("button")?.focus();
  }

  overlay.onkeydown = (ev) => {
    if (ev.key === "Escape" && !busy) close(true);
  };
  render();
}

if (typeof module !== "undefined") module.exports = { doubtsDialog, nextDoubt, doubtClock };
