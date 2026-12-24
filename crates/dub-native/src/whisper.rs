//! Transcrição nativa com whisper.cpp (`whisper-rs`).
//!
//! Modelos são arquivos GGML (`ggml-medium.bin`, `ggml-large-v3-q5_0.bin`...).
//! Procura em `DUB_MODELS_DIR/whisper/`, depois em `~/.cache/dub/whisper/`.
//! Baixe de https://huggingface.co/ggerganov/whisper.cpp/tree/main .

use dub_core::engines::{Engine, EngineInfo, Transcriber};
use dub_core::{AudioBuffer, Device, DubError, Lang, Result, Segment};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tracing::{info, warn};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

pub struct WhisperTranscriber {
    ctx: WhisperContext,
    // WhisperState não é Sync; o pipeline só chama transcribe de uma thread,
    // mas o trait exige Sync — o mutex garante.
    state: Mutex<WhisperState>,
    model_name: String,
    device: Device,
    threads: usize,
    /// Trechos da última transcrição com voz e quase nenhum texto.
    unrecognized: Mutex<Vec<(f64, f64)>>,
    /// Palavras cronometradas da última transcrição.
    last_words: Mutex<Vec<dub_core::screen_subs::TimedWord>>,
}

/// Conta as placas Vulkan uma vez, por um caminho que não derruba o
/// programa. Ver `native/vulkan_probe/vulkan_probe.cpp`: sem isto, carregar
/// qualquer modelo aborta numa máquina com o Vulkan instalado e sem driver.
#[cfg(feature = "whisper-vulkan")]
fn vulkan_probe() {
    extern "C" {
        fn dub_vulkan_device_count() -> std::os::raw::c_int;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: função C sem argumentos; a exceção C++ fica dentro dela.
        let count = unsafe { dub_vulkan_device_count() };
        if count < 0 {
            warn!("o Vulkan está instalado mas nenhum driver respondeu: a transcrição roda na CPU");
        }
    });
}

#[cfg(not(feature = "whisper-vulkan"))]
fn vulkan_probe() {}

impl WhisperTranscriber {
    /// `model` pode ser um caminho para o `.bin` ou um nome curto (`medium`,
    /// `large-v3`, `small-q5_1`...) que será resolvido nos diretórios de modelos.
    pub fn load(model: &str, device: Device, threads: usize) -> Result<Self> {
        Self::load_with_backend(model, device, threads, None)
    }

    /// Como `load`, mas consulta o `Backend` para saber se o modelo cabe na VRAM
    /// (com a margem da política de desempenho). Se não couber, usa CPU e avisa.
    pub fn load_with_backend(model: &str, device: Device, threads: usize, backend: Option<&dub_core::Backend>) -> Result<Self> {
        let path = resolve_model(model)?;
        whisper_rs::install_logging_hooks();
        vulkan_probe();

        // Sem backend de GPU compilado, o whisper.cpp roda em CPU mesmo com use_gpu=true.
        let mut device = effective_device(device);
        if device.is_gpu() {
            if let Some(b) = backend {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                match b.gpu_fits(size) {
                    dub_core::GpuFit::TooSmall { vram_mb, needed_mb } => {
                        warn!(vram_mb, needed_mb, "modelo não cabe na VRAM com margem; whisper vai para a CPU (use um modelo menor, ex. medium-q5_0, para usar a GPU)");
                        device = Device::Cpu;
                    }
                    dub_core::GpuFit::NoGpu => device = Device::Cpu,
                    _ => {}
                }
            }
        }
        let mut params = WhisperContextParameters::default();
        params.use_gpu(device.is_gpu());
        // flash attention acelera bastante em GPU; em CPU é neutro.
        params.flash_attn(device.is_gpu());

        info!(model = %path.display(), %device, "carregando whisper.cpp");
        let ctx = WhisperContext::new_with_params(&path.to_string_lossy(), params).map_err(|e| DubError::EngineUnavailable {
            engine: "whisper.cpp".into(),
            reason: format!("{e} ({})", path.display()),
        })?;
        let state = ctx
            .create_state()
            .map_err(|e| DubError::EngineUnavailable { engine: "whisper.cpp".into(), reason: e.to_string() })?;

        let model_name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| model.to_string());
        Ok(Self {
            ctx,
            state: Mutex::new(state),
            model_name,
            device,
            threads: threads.max(1),
            unrecognized: Mutex::new(Vec::new()),
            last_words: Mutex::new(Vec::new()),
        })
    }

    /// Verdadeiro se existe algum modelo resolvível com esse nome.
    pub fn model_available(model: &str) -> bool {
        resolve_model(model).is_ok()
    }
}

impl Engine for WhisperTranscriber {
    fn info(&self) -> EngineInfo {
        EngineInfo { name: "whisper.cpp".into(), model: self.model_name.clone(), device: self.device.to_string() }
    }
}

impl Transcriber for WhisperTranscriber {
    fn transcribe(&self, audio: &Path, lang_hint: Option<&Lang>) -> Result<Vec<Segment>> {
        self.run(audio, lang_hint, None)
    }

    fn transcribe_with_progress(
        &self,
        audio: &Path,
        lang_hint: Option<&Lang>,
        on_progress: Arc<dyn Fn(u8) + Send + Sync>,
    ) -> Result<Vec<Segment>> {
        self.run(audio, lang_hint, Some(on_progress))
    }

    fn unrecognized(&self) -> Vec<(f64, f64)> {
        self.unrecognized.lock().map(|u| u.clone()).unwrap_or_default()
    }

    fn words(&self) -> Vec<dub_core::screen_subs::TimedWord> {
        self.last_words.lock().map(|w| w.clone()).unwrap_or_default()
    }
}

impl WhisperTranscriber {
    /// Tamanho em bytes do arquivo do modelo, se ele estiver instalado.
    pub fn model_size(model: &str) -> Option<u64> {
        resolve_model(model).ok().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len())
    }

    fn run(
        &self,
        audio: &Path,
        lang_hint: Option<&Lang>,
        on_progress: Option<Arc<dyn Fn(u8) + Send + Sync>>,
    ) -> Result<Vec<Segment>> {
        let buf = AudioBuffer::read_wav(audio)?;
        let full = to_16k(&buf);
        // Dois cuidados antes de entregar o áudio ao whisper:
        //
        // 1. Tirar os silêncios e mapear os tempos de volta. O whisper "gruda"
        //    a primeira frase no começo de um silêncio longo (num teste, uma
        //    fala que começa aos 5,2 s saiu marcada em 0,0–4,2 s).
        // 2. Decodificar em blocos que começam numa fala e cabem numa janela
        //    de 30 s. Num áudio longo o whisper avança sozinho de janela em
        //    janela e pode pular uma janela inteira sem devolver nada: num
        //    teste com troca de voz, 32 s de fala viraram 3 palavras, e os
        //    mesmos 32 s decodificados sozinhos renderam 62.
        // Sem voz detectável não há o que transcrever. Entregar o silêncio ao
        // whisper faria ele escrever texto que ninguém disse.
        let pieces: Vec<(f64, f64)> = match SpeechMap::build(&full, 16_000) {
            Some(m) => m.pieces.iter().map(|p| (p.1, p.2)).collect(),
            None => {
                info!("nenhuma voz detectada no áudio: transcrição vazia");
                Vec::new()
            }
        };
        let chunks = plan_chunks(&full, &pieces);
        let total = chunks.len().max(1);
        let mut words: Vec<Word> = Vec::new();
        let mut raw: Vec<RawSegment> = Vec::new();
        let mut unrecognized: Vec<(f64, f64)> = Vec::new();
        let mut retried = 0usize;
        let mut recovered = 0usize;
        for (k, chunk) in chunks.iter().enumerate() {
            // Progresso do bloco dentro do total. O Arc precisa viver até o
            // fim do bloco: o whisper só guarda uma referência fraca.
            let scaled: Option<Arc<dyn Fn(u8) + Send + Sync>> = on_progress.clone().map(|outer| {
                Arc::new(move |p: u8| outer(((k as f32 + p as f32 / 100.0) / total as f32 * 100.0) as u8))
                    as Arc<dyn Fn(u8) + Send + Sync>
            });
            let (mut w, mut r) = self.decode_chunk(chunk, &full, lang_hint, scaled.clone())?;
            // Segunda tentativa só onde há sinal de perda: partes do bloco
            // com voz de sobra para tão pouco texto. O whisper às vezes deixa
            // cair um pedaço mesmo dentro de uma janela.
            for hole in chunk.holes(&w) {
                retried += 1;
                // Tudo que caiu entre o começo e o fim do buraco, pausas
                // incluídas: é esse intervalo que a nova tentativa cobre.
                let (ha, hb) = hole.span();
                let inside = |x: &Word| (x.start + x.end) / 2.0 >= ha && (x.start + x.end) / 2.0 < hb;
                let had = w.iter().filter(|x| inside(x)).count();
                // O buraco é o bloco inteiro: decodificar igual daria o mesmo;
                // tenta com os silêncios de volta e partido em dois.
                let attempts: Vec<Vec<Chunk>> = if hole == *chunk {
                    chunk.alternatives(&full)
                } else if hb - ha <= 28.0 {
                    // O trecho como está no original, com as pausas dele.
                    vec![vec![Chunk { pieces: vec![(ha, hb - ha)] }]]
                } else {
                    vec![vec![hole.clone()]]
                };
                let mut best: Option<(Vec<Word>, Vec<RawSegment>)> = None;
                for attempt in attempts {
                    let mut aw: Vec<Word> = Vec::new();
                    let mut ar: Vec<RawSegment> = Vec::new();
                    for part in &attempt {
                        let (pw, pr) = self.decode_chunk(part, &full, lang_hint, None)?;
                        aw.extend(pw);
                        ar.extend(pr);
                    }
                    let better = aw.len() >= had + 2 && aw.len() > best.as_ref().map(|b| b.0.len()).unwrap_or(0);
                    if better && plausible(&aw, hole.secs()) {
                        best = Some((aw, ar));
                    }
                }
                if let Some((aw, ar)) = best {
                    w.retain(|x| !inside(x));
                    let aw = drop_edge_repeats(&w, aw, ha, hb);
                    w.extend(aw);
                    w.sort_by(|x, y| x.start.partial_cmp(&y.start).unwrap());
                    // Dos segmentos crus sai só o que está inteiro dentro do
                    // buraco: um que atravessa a borda tem texto de fora dele.
                    r.retain(|x| x.start < ha - 0.2 || x.end > hb + 0.2);
                    r.extend(ar);
                    r.sort_by(|x, y| x.start.partial_cmp(&y.start).unwrap());
                    recovered += 1;
                }
                let now = w.iter().filter(|x| inside(x)).count();
                if hole.secs() >= 4.0 && (now as f64) < hole.secs() * 0.5 {
                    unrecognized.push(hole.span());
                }
            }
            // Depois de emendar, os segmentos do whisper já não numeram as
            // palavras: cada palavra reinicia a contagem pelo tempo.
            for (i, x) in w.iter_mut().enumerate() {
                x.seg = i as i32;
            }
            let base = words.last().map(|x| x.seg + 1).unwrap_or(0);
            let first = w.first().map(|x| x.seg).unwrap_or(0);
            for mut x in w {
                x.seg = base + (x.seg - first);
                words.push(x);
            }
            raw.extend(r);
            if let Some(cb) = &on_progress {
                cb((((k + 1) as f32 / total as f32) * 100.0) as u8);
            }
        }
        words.retain(|w| !w.text.trim().is_empty());
        info!(
            blocos = chunks.len(),
            palavras = words.len(),
            buracos = retried,
            recuperados = recovered,
            sem_texto = unrecognized.len(),
            "transcrição por blocos de fala"
        );
        for (a, b) in &unrecognized {
            warn!(
                inicio = %format!("{a:.1}"),
                fim = %format!("{b:.1}"),
                "há voz neste trecho, mas quase nenhum texto foi reconhecido: a fala pode ter sido perdida"
            );
        }
        if let Ok(mut u) = self.unrecognized.lock() {
            *u = unrecognized;
        }
        // Só entrega as palavras quando o horário delas presta.
        let timed = words_look_timed(&words);
        if let Ok(mut w) = self.last_words.lock() {
            *w = if timed {
                words
                    .iter()
                    .map(|w| dub_core::screen_subs::TimedWord { start: w.start, end: w.end, text: w.text.clone() })
                    .collect()
            } else {
                Vec::new()
            };
        }
        if timed {
            return Ok(merge_tiny(segments_from_words(&words, 0.6, 8.0)));
        }
        let mut out = Vec::with_capacity(raw.len());
        for r in &raw {
            out.push(Segment::new(out.len(), r.start, r.end.max(r.start + 0.05), r.text.clone()));
        }
        Ok(split_long(merge_tiny(out), 6.0))
    }

    /// Decodifica um bloco e devolve palavras e segmentos nos tempos do áudio original.
    fn decode_chunk(
        &self,
        chunk: &Chunk,
        full: &[f32],
        lang_hint: Option<&Lang>,
        on_progress: Option<Arc<dyn Fn(u8) + Send + Sync>>,
    ) -> Result<(Vec<Word>, Vec<RawSegment>)> {
        let mut samples = chunk.samples(full);
        // Um estalo de menos de 0,4 s não é fala; não vale uma decodificação.
        if samples.len() < MIN_CHUNK_SAMPLES {
            return Ok((Vec::new(), Vec::new()));
        }
        // Abaixo de ~1 s o whisper.cpp recusa o áudio: uma fala curta ("Sim!")
        // é completada com silêncio em vez de ser descartada.
        if samples.len() < 17_600 {
            samples.resize(17_600, 0.0);
        }
        let (mut words, mut raw) = self.decode(&samples, lang_hint, on_progress)?;
        for w in &mut words {
            w.start = chunk.to_original(w.start);
            w.end = chunk.end_to_original(w.end).max(w.start);
        }
        for r in &mut raw {
            r.start = chunk.to_original(r.start);
            r.end = chunk.end_to_original(r.end).max(r.start);
        }
        Ok((words, raw))
    }

    /// Roda o whisper sobre `samples` (16 kHz mono) e devolve as palavras com
    /// tempo e os segmentos crus, nos tempos de `samples`.
    fn decode(
        &self,
        samples: &[f32],
        lang_hint: Option<&Lang>,
        on_progress: Option<Arc<dyn Fn(u8) + Send + Sync>>,
    ) -> Result<(Vec<Word>, Vec<RawSegment>)> {
        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        params.set_n_threads(self.threads as i32);
        params.set_translate(false);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_token_timestamps(true);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        // Sem contexto entre janelas: evita repetições em loop em vídeos longos.
        params.set_no_context(true);
        let lang_str = lang_hint.map(|l| l.base().to_string());
        params.set_language(lang_str.as_deref());
        if let Some(cb) = &on_progress {
            // O whisper.cpp reporta 0..100 por janela processada. O whisper-rs
            // nunca libera a closure registrada, então ela só pode segurar uma
            // referência FRACA: se guardasse o callback (e o canal de progresso
            // dentro dele), o receptor nunca veria o canal fechar e o job
            // travaria no fim, já concluído.
            let weak: std::sync::Weak<dyn Fn(u8) + Send + Sync> = Arc::downgrade(cb);
            params.set_progress_callback_safe(move |p: i32| {
                if let Some(cb) = weak.upgrade() {
                    cb(p.clamp(0, 100) as u8);
                }
            });
        }

        let mut state = self.state.lock().map_err(|_| DubError::ChannelClosed("whisper state"))?;
        state.full(params, samples).map_err(|e| DubError::EngineFailed {
            engine: "whisper.cpp".into(),
            stage: "transcribe",
            message: e.to_string(),
        })?;

        let n = state.full_n_segments().map_err(|e| wf(e.to_string()))?;
        // Caminho preferido: palavras com tempo próprio, reagrupadas pelas
        // pausas reais da fala. Os segmentos do whisper cortam no meio de uma
        // frase e engolem pausas de 1 s — a dublagem saía adiantada num trecho
        // e atrasada no seguinte.
        let mut words: Vec<Word> = Vec::new();
        let eot = self.ctx.token_eot();
        for i in 0..n {
            let s0 = state.full_get_segment_t0(i).map_err(|e| wf(e.to_string()))? as f64 / 100.0;
            let s1 = state.full_get_segment_t1(i).map_err(|e| wf(e.to_string()))? as f64 / 100.0;
            let seg_text = state.full_get_segment_text_lossy(i).unwrap_or_default();
            if seg_text.trim().is_empty() || is_noise_marker(seg_text.trim()) {
                continue;
            }
            let nt = state.full_n_tokens(i).unwrap_or(0);
            for j in 0..nt {
                let Ok(id) = state.full_get_token_id(i, j) else { continue };
                if id >= eot {
                    continue; // marcadores especiais / de tempo
                }
                let Ok(text) = state.full_get_token_text_lossy(i, j) else { continue };
                let Ok(d) = state.full_get_token_data(i, j) else { continue };
                let t0 = (d.t0 as f64 / 100.0).clamp(s0, s1);
                let t1 = (d.t1 as f64 / 100.0).clamp(t0, s1);
                if text.starts_with(' ') || words.is_empty() || words.last().map(|w| w.seg != i).unwrap_or(false) {
                    words.push(Word { start: t0, end: t1, text: text.trim_start().to_string(), seg: i, p: d.p, tokens: 1 });
                } else if let Some(w) = words.last_mut() {
                    w.text.push_str(&text);
                    w.end = w.end.max(t1);
                    // Confiança da palavra: média da probabilidade dos seus tokens.
                    w.p = (w.p * w.tokens as f32 + d.p) / (w.tokens + 1) as f32;
                    w.tokens += 1;
                }
            }
        }
        let mut raw = Vec::with_capacity(n as usize);
        for i in 0..n {
            let t0 = state.full_get_segment_t0(i).map_err(|e| wf(e.to_string()))? as f64 / 100.0;
            let t1 = state.full_get_segment_t1(i).map_err(|e| wf(e.to_string()))? as f64 / 100.0;
            let text = state.full_get_segment_text_lossy(i).map_err(|e| wf(e.to_string()))?.trim().to_string();
            if text.is_empty() || is_noise_marker(&text) {
                continue;
            }
            raw.push(RawSegment { start: t0, end: t1, text });
        }
        Ok((words, raw))
    }

    /// Diagnóstico: os segmentos crus do whisper para um áudio 16 kHz mono,
    /// sem remoção de silêncios nem reagrupamento.
    pub fn transcribe_raw(&self, samples: &[f32], lang_hint: Option<&Lang>) -> Result<Vec<RawSegment>> {
        Ok(self.decode(samples, lang_hint, None)?.1)
    }
}

/// Dispositivo que o whisper.cpp realmente vai usar, dado o backend compilado.
/// Qualquer GPU serve ao Vulkan (NVIDIA, AMD, Intel): se só ele foi compilado,
/// uma placa NVIDIA detectada como CUDA ainda usa a GPU — via Vulkan.
pub fn effective_device(requested: Device) -> Device {
    match requested {
        Device::Cuda if cfg!(feature = "whisper-cuda") => Device::Cuda,
        Device::Cuda | Device::Vulkan | Device::DirectMl if cfg!(feature = "whisper-vulkan") => Device::Vulkan,
        Device::Metal if cfg!(feature = "whisper-metal") => Device::Metal,
        _ => {
            if requested.is_gpu() {
                info!(%requested, "whisper.cpp compilado sem esse backend de GPU; usando CPU (features: whisper-cuda / whisper-vulkan)");
            }
            Device::Cpu
        }
    }
}

fn wf(message: String) -> DubError {
    DubError::EngineFailed { engine: "whisper.cpp".into(), stage: "transcribe", message }
}

/// Whisper emite marcadores como "[MUSIC]", "(applause)", "♪" em trechos sem fala.
fn is_noise_marker(t: &str) -> bool {
    let s = t.trim();
    (s.starts_with('[') && s.ends_with(']'))
        || (s.starts_with('(') && s.ends_with(')'))
        || s.chars().all(|c| !c.is_alphanumeric())
}

/// Junta segmentos muito curtos (< 0,6 s) ao anterior — poucas palavras isoladas
/// viram dublagens picotadas.
/// Um bloco de fala entregue ao whisper de uma vez: pedaços do áudio
/// original (início, duração, em segundos) emendados sem os silêncios.
#[derive(Debug, Clone, PartialEq)]
struct Chunk {
    pieces: Vec<(f64, f64)>,
}

/// Um bloco nunca passa disso: tem que caber, com folga, na janela de 30 s.
const MAX_CHUNK_SECS: f64 = 24.0;
/// A partir daqui o bloco fecha na primeira pausa longa.
const SOFT_CHUNK_SECS: f64 = 14.0;
/// Pausa que conta como fim de assunto para fechar um bloco.
const CHUNK_PAUSE_SECS: f64 = 0.8;
/// Áudio mínimo de um bloco para valer uma decodificação (0,4 s a 16 kHz).
const MIN_CHUNK_SAMPLES: usize = 6_400;
/// Abaixo disso, um trecho com voz tem texto de menos.
const THIN_WORDS_PER_SEC: f64 = 0.8;
/// Voz mínima para um trecho ralo valer uma segunda tentativa.
const HOLE_MIN_SECS: f64 = 3.0;

impl Chunk {
    fn secs(&self) -> f64 {
        self.pieces.iter().map(|p| p.1).sum()
    }

    /// Começo e fim no áudio original.
    fn span(&self) -> (f64, f64) {
        let first = self.pieces.first().copied().unwrap_or((0.0, 0.0));
        let last = self.pieces.last().copied().unwrap_or((0.0, 0.0));
        (first.0, last.0 + last.1)
    }

    fn samples(&self, full: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity((self.secs() * 16_000.0) as usize);
        for (start, dur) in &self.pieces {
            let a = ((start * 16_000.0) as usize).min(full.len());
            let b = (((start + dur) * 16_000.0) as usize).min(full.len());
            out.extend_from_slice(&full[a..b]);
        }
        out
    }

    /// Tempo dentro do bloco → tempo no áudio original.
    fn to_original(&self, t: f64) -> f64 {
        let mut acc = 0.0;
        for (start, dur) in &self.pieces {
            if t < acc + dur {
                return start + (t - acc).max(0.0);
            }
            acc += dur;
        }
        self.span().1
    }

    /// Como [`Self::to_original`], mas para o **fim** de uma palavra: o
    /// instante exato em que um pedaço termina fica no fim dele, e não no
    /// começo do seguinte, que está do outro lado de uma pausa.
    fn end_to_original(&self, t: f64) -> f64 {
        let mut acc = 0.0;
        for (start, dur) in &self.pieces {
            if t <= acc + dur {
                return start + (t - acc).max(0.0);
            }
            acc += dur;
        }
        self.span().1
    }

    /// Partes do bloco com voz de sobra para o texto reconhecido: pedaços
    /// vizinhos com menos de [`THIN_WORDS_PER_SEC`], somando pelo menos
    /// [`HOLE_MIN_SECS`] de voz. Fala comum passa de 2 palavras por segundo e
    /// uma narração lenta fica perto de 1,7.
    fn holes(&self, words: &[Word]) -> Vec<Chunk> {
        let count = |p: &(f64, f64)| {
            words.iter().filter(|w| (w.start + w.end) / 2.0 >= p.0 && (w.start + w.end) / 2.0 < p.0 + p.1).count() as f64
        };
        let mut holes: Vec<Chunk> = Vec::new();
        let mut cur: Vec<(f64, f64)> = Vec::new();
        let mut close = |cur: &mut Vec<(f64, f64)>| {
            let secs: f64 = cur.iter().map(|p| p.1).sum();
            let found: f64 = cur.iter().map(&count).sum();
            if secs >= HOLE_MIN_SECS && found < secs * THIN_WORDS_PER_SEC {
                holes.push(Chunk { pieces: std::mem::take(cur) });
            } else {
                cur.clear();
            }
        };
        for p in &self.pieces {
            // Pedaços de menos de 1 s não decidem nada sozinhos: seguem o vizinho.
            let thin = p.1 < 1.0 || count(p) < p.1 * THIN_WORDS_PER_SEC;
            if thin {
                cur.push(*p);
            } else {
                close(&mut cur);
            }
        }
        close(&mut cur);
        holes
    }

    /// Outras formas de decodificar o mesmo trecho, para quando a primeira
    /// devolveu texto de menos: o trecho inteiro com os silêncios (se couber
    /// numa janela) e o bloco partido em dois.
    fn alternatives(&self, full: &[f32]) -> Vec<Vec<Chunk>> {
        let mut alts = Vec::new();
        let (a, b) = self.span();
        if b - a <= 28.0 && b - a > self.secs() + 0.5 {
            alts.push(vec![Chunk { pieces: vec![(a, b - a)] }]);
        }
        if self.pieces.len() >= 2 {
            let half = self.secs() / 2.0;
            let mut acc = 0.0;
            let mut cut = 1;
            for (i, p) in self.pieces.iter().enumerate() {
                acc += p.1;
                if acc >= half {
                    cut = (i + 1).clamp(1, self.pieces.len() - 1);
                    break;
                }
            }
            alts.push(vec![Chunk { pieces: self.pieces[..cut].to_vec() }, Chunk { pieces: self.pieces[cut..].to_vec() }]);
        } else if self.secs() >= 8.0 {
            let (start, dur) = self.pieces[0];
            let mid = quietest(full, start + dur * 0.35, start + dur * 0.65);
            alts.push(vec![Chunk { pieces: vec![(start, mid - start)] }, Chunk { pieces: vec![(mid, start + dur - mid)] }]);
        }
        alts
    }
}

/// O instante mais quieto entre `from` e `to` (segundos), em quadros de 20 ms.
fn quietest(full: &[f32], from: f64, to: f64) -> f64 {
    let frame = 320usize;
    let a = ((from * 16_000.0) as usize).min(full.len());
    let b = ((to * 16_000.0) as usize).min(full.len());
    let mut best = (f32::MAX, a);
    let mut i = a;
    while i + frame <= b {
        let e: f32 = full[i..i + frame].iter().map(|v| v * v).sum();
        if e < best.0 {
            best = (e, i + frame / 2);
        }
        i += frame;
    }
    best.1 as f64 / 16_000.0
}

/// Agrupa os pedaços de voz em blocos para o whisper. Cada bloco começa numa
/// fala e não passa de [`MAX_CHUNK_SECS`]; depois de [`SOFT_CHUNK_SECS`] ele
/// fecha na primeira pausa de [`CHUNK_PAUSE_SECS`]. Um pedaço contínuo maior
/// que o limite é partido no ponto mais quieto.
fn plan_chunks(full: &[f32], pieces: &[(f64, f64)]) -> Vec<Chunk> {
    // Pedaços longos demais primeiro.
    let mut parts: Vec<(f64, f64)> = Vec::new();
    for &(mut start, mut dur) in pieces {
        while dur > MAX_CHUNK_SECS {
            let cut = quietest(full, start + MAX_CHUNK_SECS * 0.6, start + MAX_CHUNK_SECS);
            parts.push((start, cut - start));
            dur -= cut - start;
            start = cut;
        }
        if dur > 0.0 {
            parts.push((start, dur));
        }
    }
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut cur_secs = 0.0;
    for p in parts {
        let gap = cur.last().map(|l| p.0 - (l.0 + l.1)).unwrap_or(0.0);
        let full_now = cur_secs + p.1 > MAX_CHUNK_SECS;
        let natural = cur_secs >= SOFT_CHUNK_SECS && gap >= CHUNK_PAUSE_SECS;
        if !cur.is_empty() && (full_now || natural) {
            chunks.push(Chunk { pieces: std::mem::take(&mut cur) });
            cur_secs = 0.0;
        }
        cur_secs += p.1;
        cur.push(p);
    }
    if !cur.is_empty() {
        chunks.push(Chunk { pieces: cur });
    }
    chunks
}

fn same_word(a: &Word, b: &Word) -> bool {
    let norm = |w: &Word| w.text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    !norm(a).is_empty() && norm(a) == norm(b)
}

/// Tira das pontas da segunda tentativa a palavra que já ficou do lado de
/// fora: uma palavra que atravessa a borda do buraco tem o meio fora dele (e
/// por isso foi mantida), mas a nova decodificação ouve o resto dela e a
/// escreve de novo.
fn drop_edge_repeats(kept: &[Word], mut retry: Vec<Word>, from: f64, to: f64) -> Vec<Word> {
    let before = kept.iter().filter(|k| (k.start + k.end) / 2.0 < from).max_by(|a, b| a.end.partial_cmp(&b.end).unwrap());
    if let (Some(k), Some(first)) = (before, retry.first()) {
        if k.end > from && same_word(k, first) {
            retry.remove(0);
        }
    }
    let after = kept.iter().filter(|k| (k.start + k.end) / 2.0 >= to).min_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
    if let (Some(k), Some(last)) = (after, retry.last()) {
        if k.start < to && same_word(k, last) {
            retry.pop();
        }
    }
    retry
}

/// Uma segunda tentativa só vale se parecer fala: não mais de 5 palavras por
/// segundo, sem a mesma sequência de três palavras repetida em laço (é assim
/// que o whisper inventa texto onde não há) e com confiança razoável.
fn plausible(words: &[Word], voiced_secs: f64) -> bool {
    if (words.len() as f64) > voiced_secs.max(1.0) * 5.0 {
        return false;
    }
    // Texto em que o próprio whisper não confia (probabilidade média dos
    // tokens abaixo de 0,4) não entra no lugar do que havia.
    if !words.is_empty() && words.iter().map(|w| w.p).sum::<f32>() / (words.len() as f32) < 0.4 {
        return false;
    }
    let norm: Vec<String> =
        words.iter().map(|w| w.text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>()).collect();
    let mut seen: HashMap<(&str, &str, &str), usize> = HashMap::new();
    for t in norm.windows(3) {
        let n = seen.entry((t[0].as_str(), t[1].as_str(), t[2].as_str())).or_default();
        *n += 1;
        if *n >= 3 {
            return false;
        }
    }
    true
}

/// Um segmento como o whisper devolveu, antes de qualquer tratamento.
#[derive(Debug, Clone)]
pub struct RawSegment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Trechos mantidos: (início no condensado, início no original, duração), em segundos.
pub type KeptPieces = Vec<(f64, f64, f64)>;

/// Diagnóstico: o áudio que o whisper recebe depois da remoção de silêncios e
/// os trechos mantidos, como (início no condensado, início no original,
/// duração). `None` quando o áudio segue inteiro.
pub fn condense(samples: &[f32]) -> Option<(Vec<f32>, KeptPieces)> {
    SpeechMap::build(samples, 16_000).map(|m| (m.samples, m.pieces))
}

/// Áudio só com os trechos de voz (silêncios removidos) e o mapa para voltar
/// aos tempos do áudio original.
struct SpeechMap {
    samples: Vec<f32>,
    /// (início no condensado, início no original, duração), em segundos.
    pieces: Vec<(f64, f64, f64)>,
}

impl SpeechMap {
    /// `None` quando não há voz detectável — aí o áudio segue inteiro.
    fn build(x: &[f32], sr: usize) -> Option<SpeechMap> {
        let frame = sr / 50; // 20 ms
        if frame == 0 || x.len() < frame * 50 {
            return None;
        }
        let rms: Vec<f32> = x.chunks(frame).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
        let mut sorted = rms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p95 = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
        let thr = (p95 * 0.12).max(0.004);
        // Regiões com voz, juntando pausas curtas (< 0,3 s) e descartando estalos (< 0,1 s).
        let mut regions: Vec<(usize, usize)> = Vec::new();
        let mut start: Option<usize> = None;
        let mut silent = 0usize;
        for (i, v) in rms.iter().enumerate() {
            if *v > thr {
                if start.is_none() {
                    start = Some(i);
                }
                silent = 0;
            } else if let Some(s0) = start {
                silent += 1;
                if silent >= 15 {
                    regions.push((s0, i + 1 - silent));
                    start = None;
                }
            }
        }
        if let Some(s0) = start {
            regions.push((s0, rms.len()));
        }
        regions.retain(|(a, b)| b - a >= 5);
        if regions.is_empty() {
            return None;
        }
        // Folga de 0,6 s em cada ponta, sem sobrepor a região vizinha: pausas
        // de até 1,2 s ficam como são e só as mais longas encurtam. Com a
        // folga antiga, de 0,15 s, as falas chegavam ao whisper coladas umas
        // nas outras e ele deixava cair palavras (5 de 32 num trecho medido).
        let pad = 30usize;
        let n = rms.len();
        let mut padded: Vec<(usize, usize)> = Vec::with_capacity(regions.len());
        for (k, (a, b)) in regions.iter().enumerate() {
            let lo = if k == 0 { 0 } else { (regions[k - 1].1 + a) / 2 };
            let hi = if k + 1 == regions.len() { n } else { (b + regions[k + 1].0) / 2 };
            padded.push((a.saturating_sub(pad).max(lo), (b + pad).min(hi)));
        }
        // Mesmo com pouco silêncio a tirar, os pedaços valem: é por eles que
        // cada bloco começa numa fala. Um bloco que começa em silêncio faz o
        // whisper escrever texto onde não há voz (3 palavras nos 5 s mudos
        // do começo de um vídeo, num teste).
        let kept: usize = padded.iter().map(|(a, b)| b - a).sum();
        let mut samples = Vec::with_capacity(kept * frame);
        let mut pieces = Vec::with_capacity(padded.len());
        for (a, b) in padded {
            let (sa, sb) = (a * frame, (b * frame).min(x.len()));
            pieces.push((samples.len() as f64 / sr as f64, sa as f64 / sr as f64, (sb - sa) as f64 / sr as f64));
            samples.extend_from_slice(&x[sa..sb]);
        }
        Some(SpeechMap { samples, pieces })
    }

    /// Tempo no áudio condensado → tempo no áudio original.
    #[cfg(test)]
    fn to_original(&self, t: f64) -> f64 {
        let mut last = self.pieces[0];
        for p in &self.pieces {
            if t < p.0 {
                break;
            }
            last = *p;
        }
        last.1 + (t - last.0).clamp(0.0, last.2)
    }
}

/// Uma palavra reconhecida, com o tempo que o whisper atribuiu a ela.
#[derive(Debug, Clone)]
struct Word {
    start: f64,
    end: f64,
    text: String,
    seg: i32,
    /// Probabilidade média que o whisper deu aos tokens da palavra (0..1).
    p: f32,
    tokens: u32,
}

/// Os tempos por palavra só servem se avançam: com áudio ruim o whisper às
/// vezes devolve todas as palavras de um segmento no mesmo instante.
fn words_look_timed(words: &[Word]) -> bool {
    if words.len() < 2 {
        return false;
    }
    let advancing = words.windows(2).filter(|w| w[1].start > w[0].start + 0.01).count();
    advancing * 10 >= (words.len() - 1) * 6
}

/// Reagrupa palavras em trechos: corta em pausas de `gap` segundos ou mais,
/// no fim de frase (. ! ? …) e, passando de `max_secs`, na próxima vírgula.
fn segments_from_words(words: &[Word], gap: f64, max_secs: f64) -> Vec<Segment> {
    let ends_sentence = |t: &str| matches!(t.trim_end_matches(['"', '\'', ')', '”']).chars().last(), Some('.' | '!' | '?' | '…'));
    let ends_clause = |t: &str| matches!(t.chars().last(), Some(',' | ';' | ':' | '—'));
    let mut out: Vec<Segment> = Vec::new();
    let mut cur: Vec<&Word> = Vec::new();
    let flush = |cur: &mut Vec<&Word>, out: &mut Vec<Segment>| {
        if let (Some(first), Some(last)) = (cur.first(), cur.last()) {
            let text = cur.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            out.push(Segment::new(out.len(), first.start, last.end.max(first.start + 0.05), text));
        }
        cur.clear();
    };
    for w in words {
        if let Some(prev) = cur.last() {
            let dur = prev.end - cur[0].start;
            let cut = w.start - prev.end >= gap
                || ends_sentence(&prev.text)
                || (dur >= max_secs && ends_clause(&prev.text))
                || dur >= max_secs * 1.5;
            if cut {
                flush(&mut cur, &mut out);
            }
        }
        cur.push(w);
    }
    flush(&mut cur, &mut out);
    out
}

fn merge_tiny(segs: Vec<Segment>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    for s in segs {
        if let Some(last) = out.last_mut() {
            if s.duration() < 0.6 && s.start - last.end < 0.3 {
                last.end = s.end;
                last.source_text.push(' ');
                last.source_text.push_str(&s.source_text);
                continue;
            }
        }
        out.push(s);
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.index = i;
    }
    out
}

/// Divide segmentos longos (> `max_secs`) em sentenças, na pontuação final,
/// repartindo o tempo proporcionalmente ao número de caracteres. Segmentos de
/// uma frase dão time-fit e dublagem muito melhores do que blocos de 20–30 s.
fn split_long(segs: Vec<Segment>, max_secs: f64) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    for s in segs {
        if s.duration() <= max_secs {
            out.push(s);
            continue;
        }
        let sentences = split_sentences(&s.source_text);
        if sentences.len() < 2 {
            out.push(s);
            continue;
        }
        let total_chars: usize = sentences.iter().map(|t| t.chars().count()).sum::<usize>().max(1);
        let mut t = s.start;
        for (i, sent) in sentences.iter().enumerate() {
            let frac = sent.chars().count() as f64 / total_chars as f64;
            let end = if i + 1 == sentences.len() { s.end } else { t + s.duration() * frac };
            out.push(Segment::new(0, t, end, sent.clone()));
            t = end;
        }
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.index = i;
    }
    out
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        cur.push(c);
        let is_end = matches!(c, '.' | '!' | '?') && chars.get(i + 1).map(|n| n.is_whitespace()).unwrap_or(true);
        if is_end && cur.trim().chars().count() > 12 {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// whisper.cpp exige 16 kHz mono. Reamostragem linear se vier diferente.
fn to_16k(a: &AudioBuffer) -> Vec<f32> {
    if a.sample_rate == 16_000 {
        return a.samples.clone();
    }
    warn!(sr = a.sample_rate, "áudio não está em 16 kHz; reamostrando para o whisper");
    let ratio = a.sample_rate as f64 / 16_000.0;
    let n = (a.samples.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let i0 = pos as usize;
            let frac = (pos - i0 as f64) as f32;
            let x0 = a.samples.get(i0).copied().unwrap_or(0.0);
            let x1 = a.samples.get(i0 + 1).copied().unwrap_or(x0);
            x0 + (x1 - x0) * frac
        })
        .collect()
}

/// Diretórios onde procurar modelos ggml (ver `dub_core::paths`).
pub fn model_dirs() -> Vec<PathBuf> {
    dub_core::paths::model_dirs(dub_core::paths::ModelKind::Whisper)
}

fn resolve_model(model: &str) -> Result<PathBuf> {
    let p = Path::new(model);
    if p.is_file() {
        return Ok(p.to_path_buf());
    }
    let candidates = [format!("ggml-{model}.bin"), format!("{model}.bin"), model.to_string()];
    for dir in model_dirs() {
        for c in &candidates {
            let f = dir.join(c);
            if f.is_file() {
                return Ok(f);
            }
        }
    }
    Err(DubError::EngineUnavailable {
        engine: "whisper.cpp".into(),
        reason: format!(
            "modelo '{model}' não encontrado em {}. Baixe ggml-{model}.bin de huggingface.co/ggerganov/whisper.cpp",
            model_dirs().iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, t: f64) -> Word {
        Word { start: t, end: t + 0.2, text: text.into(), seg: 0, p: 0.9, tokens: 1 }
    }

    #[test]
    fn chunks_start_on_speech_and_fit_one_window() {
        let full = vec![0.0f32; 16_000 * 200];
        // 40 falas de 3 s separadas por 1 s de silêncio.
        let pieces: Vec<(f64, f64)> = (0..40).map(|i| (i as f64 * 4.0, 3.0)).collect();
        let chunks = plan_chunks(&full, &pieces);
        assert!(chunks.len() >= 5);
        for c in &chunks {
            assert!(c.secs() <= MAX_CHUNK_SECS + 1e-6, "bloco de {}s não cabe na janela", c.secs());
            // Fecha na primeira pausa longa depois do tamanho-alvo.
            assert!(c.secs() >= SOFT_CHUNK_SECS || c == chunks.last().unwrap());
        }
        // Nada se perde nem se repete: os blocos cobrem todos os pedaços, em ordem.
        let all: Vec<(f64, f64)> = chunks.iter().flat_map(|c| c.pieces.clone()).collect();
        assert_eq!(all, pieces);
    }

    #[test]
    fn a_long_unbroken_stretch_is_split_at_its_quietest_point() {
        // 60 s contínuos, com um instante quieto perto dos 20 s.
        let mut full = vec![0.5f32; 16_000 * 60];
        for v in &mut full[16_000 * 20..16_000 * 20 + 800] {
            *v = 0.0;
        }
        let chunks = plan_chunks(&full, &[(0.0, 60.0)]);
        assert!(chunks.len() >= 3);
        assert!(chunks.iter().all(|c| c.secs() <= MAX_CHUNK_SECS + 1e-6));
        let first_end = chunks[0].span().1;
        assert!((first_end - 20.0).abs() < 0.1, "cortou em {first_end}, não no ponto quieto");
        let covered: f64 = chunks.iter().map(Chunk::secs).sum();
        assert!((covered - 60.0).abs() < 1e-6);
    }

    #[test]
    fn chunk_times_map_back_to_the_original_audio() {
        let c = Chunk { pieces: vec![(10.0, 2.0), (15.0, 3.0)] };
        assert_eq!(c.span(), (10.0, 18.0));
        assert!((c.to_original(0.5) - 10.5).abs() < 1e-9);
        // Depois do primeiro pedaço (2 s), o tempo cai no segundo, sem a pausa.
        assert!((c.to_original(2.5) - 15.5).abs() < 1e-9);
        assert!((c.to_original(99.0) - 18.0).abs() < 1e-9);
        let full = vec![0.25f32; 16_000 * 20];
        assert_eq!(c.samples(&full).len(), 16_000 * 5);
    }

    #[test]
    fn a_stretch_with_voice_and_too_little_text_is_a_hole() {
        // Bloco de quatro pedaços de 4 s; fala normal no 1º e no 4º, e só
        // duas palavras nos 8 s do meio (o caso real: 4 palavras em 8 s).
        let c = Chunk { pieces: vec![(0.0, 4.0), (5.0, 4.0), (10.0, 4.0), (15.0, 4.0)] };
        let mut words: Vec<Word> = (0..8).map(|i| word("a", i as f64 * 0.5)).collect();
        words.push(word("b", 6.0));
        words.push(word("b", 11.0));
        words.extend((0..8).map(|i| word("c", 15.0 + i as f64 * 0.5)));
        let holes = c.holes(&words);
        assert_eq!(holes, vec![Chunk { pieces: vec![(5.0, 4.0), (10.0, 4.0)] }]);
        assert_eq!(holes[0].span(), (5.0, 14.0));
        // Narração lenta, 1,7 palavra por segundo: nenhum buraco.
        let slow: Vec<Word> = (0..40).map(|i| word("d", i as f64 * 0.58)).collect();
        assert!(Chunk { pieces: vec![(0.0, 10.0), (10.5, 10.0)] }.holes(&slow).is_empty());
        // Um "sim" de 2 s está certo: trecho curto não é buraco.
        assert!(Chunk { pieces: vec![(0.0, 2.0)] }.holes(&[word("sim", 0.5)]).is_empty());
        // Bloco inteiro ralo (3 palavras em 20 s): o buraco é o bloco, e as
        // outras formas de decodificar incluem os silêncios de volta.
        let whole = Chunk { pieces: vec![(0.0, 10.0), (13.0, 10.0)] };
        let three: Vec<Word> = (0..3).map(|i| word("e", i as f64)).collect();
        assert_eq!(whole.holes(&three), vec![whole.clone()]);
        let alts = whole.alternatives(&vec![0.0f32; 16_000 * 30]);
        assert_eq!(alts[0], vec![Chunk { pieces: vec![(0.0, 23.0)] }]);
        assert_eq!(alts[1].len(), 2);
    }

    #[test]
    fn a_word_across_the_edge_of_a_hole_is_not_written_twice() {
        let w = |text: &str, a: f64, b: f64| Word { start: a, end: b, text: text.into(), seg: 0, p: 0.9, tokens: 1 };
        // Buraco de 10 a 20 s. "história" vai de 9,5 a 10,3 (meio em 9,9:
        // ficou de fora) e "depois" de 19,8 a 20,6 (meio em 20,2: também).
        let kept = vec![w("uma", 9.0, 9.4), w("história", 9.5, 10.3), w("depois", 19.8, 20.6), w("disso", 20.7, 21.0)];
        let retry = vec![w("História,", 10.0, 10.3), w("que", 11.0, 11.2), w("ninguém", 12.0, 12.5), w("depois", 19.8, 20.0)];
        let out = drop_edge_repeats(&kept, retry, 10.0, 20.0);
        assert_eq!(out.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), vec!["que", "ninguém"]);
        // Palavra igual, mas que não encosta na borda: são duas falas, ficam as duas.
        let kept = vec![w("não", 8.0, 8.3), w("não", 21.0, 21.3)];
        let retry = vec![w("não", 10.5, 10.8), w("sei", 11.0, 11.2), w("não", 19.0, 19.3)];
        assert_eq!(drop_edge_repeats(&kept, retry, 10.0, 20.0).len(), 3);
    }

    #[test]
    fn a_word_ending_at_the_end_of_a_piece_stays_before_the_pause() {
        let c = Chunk { pieces: vec![(10.0, 2.0), (15.0, 3.0)] };
        // O fim exato do primeiro pedaço é 12,0 s, não 15,0 s.
        assert!((c.end_to_original(2.0) - 12.0).abs() < 1e-9);
        // Um começo nesse mesmo instante já é o do pedaço seguinte.
        assert!((c.to_original(2.0) - 15.0).abs() < 1e-9);
        assert!((c.end_to_original(2.5) - 15.5).abs() < 1e-9);
    }

    #[test]
    fn a_retry_is_rejected_when_it_looks_invented() {
        // Laço: a mesma sequência de três palavras de novo e de novo.
        let looped: Vec<Word> = (0..30).map(|i| word(["thank", "you", "very"][i % 3], i as f64 * 0.3)).collect();
        assert!(!plausible(&looped, 10.0));
        // Texto demais para o tempo de voz.
        let flood: Vec<Word> = (0..80).map(|i| word(&format!("w{i}"), i as f64 * 0.05)).collect();
        assert!(!plausible(&flood, 4.0));
        // Fala comum passa.
        let fine: Vec<Word> = (0..20).map(|i| word(&format!("w{i}"), i as f64 * 0.5)).collect();
        assert!(plausible(&fine, 10.0));
        // O mesmo texto, mas com o whisper inseguro de cada palavra: fica de fora.
        let unsure: Vec<Word> = fine
            .iter()
            .cloned()
            .map(|mut w| {
                w.p = 0.2;
                w
            })
            .collect();
        assert!(!plausible(&unsure, 10.0));
    }

    #[test]
    fn speech_map_removes_silence_and_maps_back() {
        let sr = 16_000usize;
        let mut x = vec![0.0f32; sr * 12];
        let mut seed = 3u32;
        let mut noise = |a: usize, b: usize, x: &mut Vec<f32>| {
            for v in x.iter_mut().take(b * sr / 10).skip(a * sr / 10) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.2;
            }
        };
        noise(52, 80, &mut x); // voz de 5,2 a 8,0 s
        noise(100, 115, &mut x); // e de 10,0 a 11,5 s
        let m = SpeechMap::build(&x, sr).expect("há silêncio para remover");
        let dur = m.samples.len() as f64 / sr as f64;
        // 4,3 s de voz mais a folga de 0,6 s em cada ponta; dos 7,7 s de
        // silêncio, sobram os que ficam dentro da folga.
        assert!(dur < 7.0, "condensado tem {dur}s");
        // O condensado começa 0,6 s antes da primeira fala (a folga).
        assert!((m.to_original(0.7) - 5.3).abs() < 0.2, "{}", m.to_original(0.7));
        // Um instante dentro da segunda região volta para depois de 10 s.
        let t2 = m.pieces[1].0 + 0.5;
        assert!(m.to_original(t2) > 9.8 && m.to_original(t2) < 11.6);
        // Áudio sem silêncio: um pedaço só, do começo ao fim.
        let mut y = vec![0.0f32; sr * 5];
        noise(0, 50, &mut y);
        let whole = SpeechMap::build(&y, sr).expect("há voz");
        assert_eq!(whole.pieces.len(), 1);
        assert!((whole.pieces[0].2 - 5.0).abs() < 0.05);
        // Pouco silêncio (menos de 10%) ainda é tirado das pontas: o bloco
        // tem que começar na fala, não 1 s antes dela.
        let mut z = vec![0.0f32; sr * 20];
        noise(15, 200, &mut z);
        let lead = SpeechMap::build(&z, sr).expect("há voz");
        assert!(lead.pieces[0].1 > 0.8, "começa em {}", lead.pieces[0].1);
        // Só silêncio: sem pedaços.
        assert!(SpeechMap::build(&vec![0.0f32; sr * 5], sr).is_none());
    }

    #[test]
    fn words_regroup_on_pauses_and_sentences() {
        let w = |a: f64, b: f64, t: &str| Word { start: a, end: b, text: t.into(), seg: 0, p: 0.9, tokens: 1 };
        let words = vec![
            w(0.0, 0.3, "Old"),
            w(0.3, 0.7, "tales,"),
            w(0.7, 1.0, "told"),
            w(2.0, 2.4, "again."), // pausa de 1 s antes
            w(2.5, 2.9, "New"),
            w(2.9, 3.3, "start."),
        ];
        assert!(words_look_timed(&words));
        let segs = segments_from_words(&words, 0.6, 8.0);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].source_text, "Old tales, told");
        assert!((segs[1].start - 2.0).abs() < 1e-6);
        assert_eq!(segs[2].source_text, "New start.");
        // Tempos todos iguais: não confia.
        let flat: Vec<Word> = (0..5).map(|_| w(1.0, 1.0, "x")).collect();
        assert!(!words_look_timed(&flat));
    }

    #[test]
    fn noise_markers() {
        assert!(is_noise_marker("[MUSIC]"));
        assert!(is_noise_marker("(applause)"));
        assert!(is_noise_marker("♪ ♪"));
        assert!(!is_noise_marker("Hello there"));
    }

    #[test]
    fn merges_tiny_segments() {
        let v = vec![Segment::new(0, 0.0, 2.0, "Hello"), Segment::new(1, 2.1, 2.4, "there"), Segment::new(2, 4.0, 6.0, "Bye")];
        let m = merge_tiny(v);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].source_text, "Hello there");
        assert_eq!(m[1].index, 1);
    }

    #[test]
    fn splits_long_segment_by_sentence() {
        let v = vec![Segment::new(0, 0.0, 20.0, "First sentence is here. Second one follows it! Third one ends?")];
        let r = split_long(v, 12.0);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].start, 0.0);
        assert_eq!(r[2].end, 20.0);
        assert!(r[0].end > 5.0 && r[0].end < 9.0, "{}", r[0].end);
        assert_eq!(r[1].index, 1);
    }

    #[test]
    fn missing_model_is_clear_error() {
        let e = resolve_model("definitely-not-a-model").unwrap_err().to_string();
        assert!(e.contains("não encontrado"));
    }
}

#[cfg(all(test, feature = "whisper-vulkan"))]
mod vulkan_tests {
    /// O defeito da 0.6.2 e anteriores: com a biblioteca do Vulkan instalada e
    /// nenhum driver, contar as placas lançava uma exceção C++ e o programa
    /// abortava ao carregar qualquer modelo, mesmo para rodar na CPU. Se a
    /// sonda deixar a exceção escapar, este teste não falha: ele derruba o
    /// processo de testes inteiro, que é o mesmo sinal.
    #[test]
    fn sem_driver_vulkan_a_sonda_nao_derruba_o_programa() {
        extern "C" {
            fn dub_vulkan_device_count() -> std::os::raw::c_int;
        }
        // Só este teste do crate toca no Vulkan: esconde os drivers antes
        // da primeira (e única) inicialização dele.
        std::env::set_var("VK_DRIVER_FILES", "/nao/existe.json");
        std::env::set_var("VK_ICD_FILENAMES", "/nao/existe.json");
        super::vulkan_probe();
        // Depois da sonda o ggml não tenta de novo: responde sem lançar.
        let count = unsafe { dub_vulkan_device_count() };
        if cfg!(target_os = "linux") {
            assert!(count <= 0, "com os drivers escondidos não pode haver placa: {count}");
        }
    }
}
