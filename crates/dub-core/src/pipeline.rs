//! Orquestração do pipeline de dublagem.
//!
//! ```text
//!  áudio ─► [separar] ─► voz ─► [transcrever] ─► [diarizar] ─► segmentos
//!                        │                                        │
//!                      fundo                        ┌─────────────┴─────────────┐
//!                        │                          ▼                           ▼
//!                        │                 worker TRADUÇÃO ──canal──► worker SÍNTESE
//!                        │                   (CPU)                      (GPU ou CPU)
//!                        │                                                  │
//!                        └──────────────► [time-fit + mixagem] ◄────────────┘
//!                                                  │
//!                                              dub.wav
//! ```
//!
//! As etapas de tradução e síntese são encadeadas por canais: assim que um lote
//! é traduzido ele já vai para a síntese, e a tradução do lote seguinte começa.
//! Com GPU, a síntese (etapa mais pesada) fica na GPU enquanto a tradução usa a
//! CPU — é o "processamento em conjunto".

use crate::audio::AudioBuffer;
use crate::audio::{rms_of, soft_limit_channels};
use crate::engines::EngineSet;
use crate::error::{DubError, Result};
use crate::segment::{clean_caption_text, merge_fragments, split_long, Lang, Segment, SegmentKind, Speaker};
use crate::timing::{plan_all, TimingConfig};
use crossbeam_channel::{bounded, Sender};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use tracing::{debug, info, warn};

/// Etapas do pipeline, para progresso/UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Separate,
    Transcribe,
    Diarize,
    Translate,
    Synthesize,
    Fit,
    Mix,
    Done,
}

/// Evento de progresso emitido pelo pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub stage: Stage,
    /// Itens concluídos nesta etapa (segmentos, ou 0/1 para etapas únicas).
    pub done: usize,
    pub total: usize,
    pub message: String,
}

/// Como esticar/comprimir áudio para o time-fit. `dub-media` implementa com
/// ffmpeg `atempo` (preserva o tom); o core traz um fallback simples.
pub trait Stretcher: Send + Sync {
    /// `speed > 1` encurta o áudio.
    fn stretch(&self, audio: &AudioBuffer, speed: f32) -> Result<AudioBuffer>;
}

/// Fallback: reamostragem linear. **Muda o tom** — só para quando não há ffmpeg.
pub struct NaiveStretcher;

impl Stretcher for NaiveStretcher {
    fn stretch(&self, audio: &AudioBuffer, speed: f32) -> Result<AudioBuffer> {
        if (speed - 1.0).abs() < 1e-3 || audio.is_empty() {
            return Ok(audio.clone());
        }
        let n_out = (audio.samples.len() as f32 / speed).round().max(1.0) as usize;
        let mut out = Vec::with_capacity(n_out);
        for i in 0..n_out {
            let pos = i as f32 * speed;
            let i0 = pos.floor() as usize;
            let frac = pos - i0 as f32;
            let a = audio.samples.get(i0).copied().unwrap_or(0.0);
            let b = audio.samples.get(i0 + 1).copied().unwrap_or(a);
            out.push(a + (b - a) * frac);
        }
        Ok(AudioBuffer::new(audio.sample_rate, out))
    }
}

/// O que fazer com trechos cantados.
///
/// Canto dublado por TTS vira um narrador falando por cima da música — nunca
/// soa bem. Em `Auto`, o pipeline mede, com a voz e o fundo separados, quais
/// trechos têm música tão alta quanto a voz; esses são tratados como canto:
/// a voz original fica na mix e a tradução vai só para a legenda. Fala comum
/// (introdução, diálogo no meio do clipe) continua dublada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ContentMode {
    /// Decide por trecho: mantém o canto original e dubla a fala.
    Auto,
    /// Dubla todos os trechos, inclusive canto (padrão).
    #[default]
    Speech,
    /// É música: mantém o canto original e dubla só o que for claramente falado.
    Music,
}

impl std::fmt::Display for ContentMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ContentMode::Auto => "auto",
            ContentMode::Speech => "speech",
            ContentMode::Music => "music",
        })
    }
}

impl std::str::FromStr for ContentMode {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(ContentMode::Auto),
            "speech" | "fala" => Ok(ContentMode::Speech),
            "music" | "musica" | "música" => Ok(ContentMode::Music),
            other => Err(format!("modo de conteúdo desconhecido: {other} (auto | speech | music)")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineConfig {
    pub source_lang: Option<Lang>,
    pub target_lang: Lang,
    /// Tamanho do lote enviado ao tradutor (e ao canal de síntese).
    pub translate_batch: usize,
    /// Usar separação voz/fundo se houver `Separator`.
    pub separate: bool,
    /// Usar diarização se houver `Diarizer`.
    pub diarize: bool,
    /// Estimar se cada voz original é masculina ou feminina (pelo tom), para
    /// engines que escolhem a voz da dublagem por trecho/falante.
    pub detect_gender: bool,
    /// Com voz isolada, ajustar início/fim de cada trecho ao instante em que a
    /// voz original realmente soa (o whisper marca com folga, sobretudo em canto).
    pub align_to_voice: bool,
    /// Falas lidas da legenda que o vídeo mostra na tela. Quando há, o texto
    /// delas vale mais que o da transcrição, e o rótulo decide quem fala.
    #[serde(skip)]
    pub screen_lines: Vec<crate::screen_subs::ScreenLine>,
    /// Aproximar a dublagem da voz original: tom (até ±4 semitons) e brilho.
    pub match_voice: bool,
    /// Volume do fundo original na mixagem final (0..1).
    pub background_gain: f32,
    /// Sem separador de voz/fundo, o áudio original inteiro vira o fundo e é
    /// abaixado para este volume só enquanto a voz dublada toca (*ducking*);
    /// música e efeitos fora da fala ficam intactos.
    pub duck_gain: f32,
    /// Com separação, o instrumental é abaixado para este volume só enquanto a
    /// voz dublada toca (*sidechain*); fora da fala fica em `background_gain`.
    /// 1.0 desliga.
    #[serde(default = "default_music_duck_gain")]
    pub music_duck_gain: f32,
    /// Volume da voz dublada (0..1).
    pub voice_gain: f32,
    /// Quantos dB a voz dublada fica **acima** do fundo (música/efeitos) nos
    /// trechos em que ela toca. Fala sobre música só é entendida com uns 6 dB
    /// de folga; com 0 ou menos, a dublagem "some" dentro da música.
    #[serde(default = "default_voice_over_music_db")]
    pub voice_over_music_db: f32,
    /// Tratar a voz dublada antes da mixagem: passa-altas em 110 Hz, presença
    /// (+3 dB em 3 kHz) e compressor — voz clara e estável sobre a música.
    #[serde(default = "default_true")]
    pub voice_polish: bool,
    /// Em trechos sobrepostos, reduz a voz dublada por este fator (fica mais
    /// natural do que duas dublagens brigando).
    pub overlap_gain: f32,
    /// Fala, música ou decidir por trecho.
    #[serde(default)]
    pub content: ContentMode,
    /// Ajustar o volume final para o mesmo nível (RMS) do áudio original, em
    /// vez de deixar a mix mais baixa que a faixa original do vídeo.
    #[serde(default = "default_true")]
    pub match_loudness: bool,
    /// Cada fala dublada segue o volume da fala do ator: o grito sai mais
    /// alto e o sussurro mais baixo, em vez de todas no mesmo nível.
    #[serde(default = "default_true")]
    pub follow_actor_level: bool,
    /// Acima disto (caracteres de tradução por segundo de fala original) a
    /// frase sairia corrida; tenta-se uma tradução mais curta. As vozes em
    /// português falam ~14,5 caracteres/s em ritmo normal.
    #[serde(default = "default_max_chars_per_sec")]
    pub max_chars_per_sec: f32,
    /// Trechos mais longos que isto são quebrados antes da tradução/TTS.
    #[serde(default = "default_max_segment_secs")]
    pub max_segment_secs: f64,
    pub timing: TimingConfig,
    /// Sample rate da trilha final.
    pub sample_rate: u32,
}

fn default_music_duck_gain() -> f32 {
    0.5
}
fn default_voice_over_music_db() -> f32 {
    6.0
}
fn default_true() -> bool {
    true
}
fn default_max_chars_per_sec() -> f32 {
    16.5
}
fn default_max_segment_secs() -> f64 {
    8.0
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            source_lang: Some(Lang::en()),
            target_lang: Lang::pt_br(),
            translate_batch: 8,
            separate: true,
            diarize: true,
            detect_gender: true,
            align_to_voice: true,
            screen_lines: Vec::new(),
            match_voice: true,
            background_gain: 0.9,
            duck_gain: 0.2,
            music_duck_gain: 0.5,
            voice_gain: 1.0,
            voice_over_music_db: default_voice_over_music_db(),
            voice_polish: true,
            overlap_gain: 0.6,
            content: ContentMode::Speech,
            match_loudness: true,
            follow_actor_level: true,
            max_chars_per_sec: 16.5,
            max_segment_secs: 8.0,
            timing: TimingConfig::default(),
            sample_rate: 44_100,
        }
    }
}

/// Entrada de um trabalho de dublagem.
pub struct DubJob {
    /// WAV mono 16 kHz do áudio original completo.
    pub audio: PathBuf,
    /// Opcional: o mesmo áudio em alta qualidade (estéreo, 44,1 kHz), para a
    /// separação voz/instrumental e para o fundo da mixagem.
    pub audio_hq: Option<PathBuf>,
    /// Diretório de trabalho (arquivos intermediários).
    pub work_dir: PathBuf,
    /// Pasta de áudios sintetizados, indexados pela assinatura de cada fala.
    /// Com ela, uma fala cujo texto, voz e modelo não mudaram não é gerada de
    /// novo. `None` desliga o reaproveitamento.
    pub audio_cache: Option<PathBuf>,
}

/// Tudo que a dublagem precisa depois de ouvir o vídeo: as falas (com tempo,
/// falante e medidas da voz original) e as trilhas separadas. É o ponto de
/// retomada da redublagem — refazer a voz não exige separar, transcrever nem
/// identificar falantes outra vez.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prepared {
    pub segments: Vec<Segment>,
    /// Voz isolada (ou o áudio original, sem separação).
    pub voice_path: PathBuf,
    pub background_path: Option<PathBuf>,
    /// Houve separação voz/fundo de verdade.
    pub separated: bool,
    /// O fundo é o original inteiro, abaixado sob a fala.
    pub ducked: bool,
    /// Trechos (início, fim) com voz e quase nenhum texto reconhecido.
    #[serde(default)]
    pub unrecognized: Vec<(f64, f64)>,
}

/// Saída do pipeline.
/// Trilha só com a voz dublada, como a mixagem a deixa: provisória até o
/// projeto ser gravado.
pub const VOICE_TRACK_PENDING: &str = "voice_dubbed.next.wav";
/// A mesma trilha depois de publicada junto com o projeto.
pub const VOICE_TRACK: &str = "voice_dubbed.wav";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DubOutput {
    /// Trilha final (voz dublada + fundo), pronta para remux.
    pub mixed_wav: PathBuf,
    /// Só a voz dublada, alinhada no tempo.
    pub voice_wav: PathBuf,
    /// Fundo separado (None se não houve separação).
    pub background_wav: Option<PathBuf>,
    pub segments: Vec<Segment>,
    /// Legendas no idioma de destino (SRT), geradas de brinde.
    pub srt: PathBuf,
    /// Legenda com o texto reconhecido no idioma original.
    pub srt_source: PathBuf,
    /// As falas como entraram na síntese (tempos originais, tradução e
    /// assinatura do áudio): é o que um projeto guarda para redublar depois.
    #[serde(default)]
    pub project_segments: Vec<Segment>,
    /// Onde cada fala dublada termina de verdade na trilha (índice da fala,
    /// segundos), depois do encaixe: pode passar do fim da fala original.
    #[serde(default)]
    pub dub_ends: Vec<(usize, f64)>,
    /// Trilhas de onde a dublagem partiu (ver [`Prepared`]).
    #[serde(default)]
    pub voice_path: PathBuf,
    #[serde(default)]
    pub separated: bool,
    #[serde(default)]
    pub ducked: bool,
    /// Trechos (início, fim) com voz e quase nenhum texto reconhecido.
    #[serde(default)]
    pub unrecognized: Vec<(f64, f64)>,
    /// Falas cujo áudio foi gerado nesta execução.
    #[serde(default)]
    pub synthesized: usize,
    /// Falas cujo áudio veio do cache (nada mudou nelas).
    #[serde(default)]
    pub reused: usize,
}

pub struct Pipeline {
    engines: EngineSet,
    stretcher: Arc<dyn Stretcher>,
    config: PipelineConfig,
    cancel: Arc<AtomicBool>,
}

impl Pipeline {
    pub fn new(engines: EngineSet, config: PipelineConfig) -> Self {
        Self { engines, stretcher: Arc::new(NaiveStretcher), config, cancel: Arc::new(AtomicBool::new(false)) }
    }

    pub fn with_stretcher(mut self, s: Arc<dyn Stretcher>) -> Self {
        self.stretcher = s;
        self
    }

    /// Handle para cancelar de outra thread.
    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    fn check_cancel(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(DubError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Executa o pipeline completo. `progress` recebe eventos; pode ser um canal
    /// com buffer grande ou `None`.
    pub fn run(&self, job: &DubJob, progress: Option<Sender<Progress>>) -> Result<DubOutput> {
        let prepared = self.prepare(job, progress.clone())?;
        self.finish(job, prepared, progress)
    }

    /// Etapas 1 a 3: separa, transcreve, identifica falantes e mede a voz
    /// original. Não traduz nem sintetiza.
    pub fn prepare(&self, job: &DubJob, progress: Option<Sender<Progress>>) -> Result<Prepared> {
        std::fs::create_dir_all(&job.work_dir)?;
        let report = |stage: Stage, done: usize, total: usize, msg: &str| {
            if let Some(p) = &progress {
                let _ = p.send(Progress { stage, done, total, message: msg.to_string() });
            }
        };

        for (role, info) in self.engines.describe() {
            info!(role, engine = %info.name, model = %info.model, device = %info.device, "engine");
        }

        // 1. Separação ---------------------------------------------------------
        let (voice_path, background_path) = match (&self.engines.separator, self.config.separate) {
            (Some(sep), true) => {
                report(Stage::Separate, 0, 100, "separando voz e fundo");
                let src = job.audio_hq.as_ref().unwrap_or(&job.audio);
                let on_progress: Arc<dyn Fn(u8) + Send + Sync> = {
                    let progress = progress.clone();
                    Arc::new(move |pct: u8| {
                        if let Some(p) = &progress {
                            let _ = p.send(Progress {
                                stage: Stage::Separate,
                                done: pct.min(100) as usize,
                                total: 100,
                                message: format!("separando voz e fundo {pct}%"),
                            });
                        }
                    })
                };
                let (v, b) = sep.separate_with_progress(src, &job.work_dir, on_progress)?;
                report(Stage::Separate, 100, 100, "separação concluída");
                (v, Some(b))
            }
            _ => {
                // Sem separação: o original inteiro é o fundo (com ducking na
                // mixagem). Perder a música/ruído seria pior do que ouvi-los
                // baixinho sob a dublagem.
                (job.audio.clone(), Some(job.audio.clone()))
            }
        };
        let ducked = self.engines.separator.is_none() || !self.config.separate;
        self.check_cancel()?;

        // 2. Transcrição -------------------------------------------------------
        report(Stage::Transcribe, 0, 100, "transcrevendo");
        let on_progress: Arc<dyn Fn(u8) + Send + Sync> = {
            let progress = progress.clone();
            Arc::new(move |pct: u8| {
                if let Some(p) = &progress {
                    let _ = p.send(Progress {
                        stage: Stage::Transcribe,
                        done: pct.min(100) as usize,
                        total: 100,
                        message: format!("transcrevendo {pct}%"),
                    });
                }
            })
        };
        let mut segments =
            self.engines.transcriber.transcribe_with_progress(&voice_path, self.config.source_lang.as_ref(), on_progress)?;
        // Marcações de legenda ([Music], >>, ♪…) não são fala: fora antes de
        // traduzir, senão o TTS lê "música" em voz alta.
        for s in segments.iter_mut() {
            s.source_text = clean_caption_text(&s.source_text);
        }
        segments.retain(|s| !s.source_text.trim().is_empty() && s.end > s.start);
        log_marks("reconhecimento", &segments);
        // Legenda da tela: o texto e a divisão das falas vêm dela; o horário,
        // das palavras que a transcrição cronometrou.
        if !self.config.screen_lines.is_empty() {
            let words = self.engines.transcriber.words();
            if words.is_empty() {
                warn!("a legenda da tela foi lida, mas esta transcrição não dá o horário de cada palavra: fica o texto da transcrição");
            } else {
                let before = segments.len();
                let r = crate::screen_subs::reconcile(&segments, &words, &self.config.screen_lines);
                info!(
                    transcricao = before,
                    legenda = self.config.screen_lines.len(),
                    resultado = r.segments.len(),
                    corrigidas = r.corrected,
                    sem_voz = r.unheard,
                    so_voz = r.voice_only,
                    avisos_fora = r.dropped,
                    "texto das falas tirado da legenda da tela"
                );
                report(
                    Stage::Transcribe,
                    100,
                    100,
                    &format!(
                        "legenda da tela: {} falas ({} com texto corrigido, {} só na voz)",
                        r.heard + r.unheard,
                        r.corrected,
                        r.voice_only
                    ),
                );
                segments = r.segments;
                log_marks("legenda da tela", &segments);
            }
        }
        // O reconhecimento às vezes marca o início de uma fala muitos segundos
        // antes de a voz começar. Com a voz isolada em mãos, cada trecho vai
        // para onde há voz antes de juntar frases: um trecho esticado assim
        // não cabia na junção e a frase saía cortada em duas, com a primeira
        // metade dublada fora de hora.
        if background_path.is_some() && self.engines.separator.is_some() && self.config.separate && self.config.align_to_voice {
            if let Ok(voice) = AudioBuffer::read_wav(&voice_path) {
                // Fronteiras primeiro, enquanto as falas ainda estão coladas
                // como o reconhecimento as deixou.
                align_boundaries_to_pauses(&mut segments, &voice);
                log_marks("fronteiras (1ª)", &segments);
                snap_to_voice(&mut segments, &voice);
                log_marks("voz (1ª)", &segments);
            }
        }
        // Frases cortadas no meio pela legenda viram uma só antes da tradução.
        let before_merge = segments.len();
        segments = merge_fragments(segments, self.config.max_segment_secs.max(2.0));
        if segments.len() != before_merge {
            info!(antes = before_merge, depois = segments.len(), "pedaços de frase juntados");
        }
        // Vale para qualquer transcritor (whisper em Python, legenda pronta…):
        // blocos de 15–20 s não têm como ser encaixados nem dublados direito.
        let before_split = segments.len();
        segments = split_long(segments, self.config.max_segment_secs.max(2.0));
        if segments.len() != before_split {
            info!(antes = before_split, depois = segments.len(), "trechos longos quebrados");
        }
        for (i, s) in segments.iter_mut().enumerate() {
            s.index = i;
        }
        // Voz sem texto: o transcritor achou voz, mas quase nenhuma palavra.
        // Não há como dublar o que não foi reconhecido; o que dá é avisar.
        let unrecognized = self.engines.transcriber.unrecognized();
        let transcribe_msg = if unrecognized.is_empty() {
            format!("{} segmentos", segments.len())
        } else {
            let at: Vec<String> = unrecognized.iter().map(|(a, _)| format!("{}:{:02}", *a as u64 / 60, *a as u64 % 60)).collect();
            warn!(trechos = unrecognized.len(), em = %at.join(", "), "voz sem texto reconhecido: fala possivelmente perdida");
            format!("{} segmentos; voz sem texto reconhecido em {}", segments.len(), at.join(", "))
        };
        report(Stage::Transcribe, 100, 100, &transcribe_msg);
        self.check_cancel()?;

        // 3. Diarização --------------------------------------------------------
        if let (Some(dia), true) = (&self.engines.diarizer, self.config.diarize) {
            report(Stage::Diarize, 0, 1, "identificando falantes");
            segments = dia.diarize(&voice_path, segments)?;
            let cues = crate::screen_subs::apply_cues(&mut segments);
            if cues.characters > 0 {
                info!(
                    personagens = cues.characters,
                    confirmadas = cues.resolved,
                    trocadas = cues.reassigned,
                    "quem fala decidido pela legenda da tela"
                );
            }
            let mut n_spk = dia.speakers().len();
            if cues.characters > 0 {
                let mut seen: Vec<&crate::Speaker> = segments.iter().filter_map(|s| s.speaker.as_ref()).collect();
                seen.sort_by(|a, b| a.0.cmp(&b.0));
                seen.dedup();
                n_spk = seen.len();
            }
            let doubtful: Vec<String> = segments
                .iter()
                .filter(|s| matches!(s.speaker_status, Some(st) if st != crate::SpeakerStatus::Confirmed))
                .map(|s| format!("{}:{:02}", s.start as u64 / 60, s.start as u64 % 60))
                .collect();
            let msg = if doubtful.is_empty() {
                format!("{n_spk} falantes")
            } else {
                format!("{n_spk} falantes; {} falas sem certeza do falante (em {})", doubtful.len(), doubtful.join(", "))
            };
            report(Stage::Diarize, 1, 1, &msg);
        }
        self.check_cancel()?;

        if segments.is_empty() {
            return Err(DubError::Audio("nenhuma fala detectada".into()));
        }

        log_marks("juntar e quebrar", &segments);

        // 3a. Limpeza e alinhamento pela voz isolada ----------------------------
        let before = segments.len();
        segments.retain(|s| !is_ghost(s));
        if segments.len() != before {
            info!(removidos = before - segments.len(), "trechos fantasma descartados");
        }
        if segments.is_empty() {
            return Err(DubError::Audio("nenhuma fala detectada".into()));
        }
        let separated = background_path.is_some() && self.engines.separator.is_some() && self.config.separate;
        if separated && self.config.align_to_voice {
            if let Ok(voice) = AudioBuffer::read_wav(&voice_path) {
                let pauses = align_boundaries_to_pauses(&mut segments, &voice);
                info!(fronteiras = pauses, "fronteiras entre falas levadas para a pausa da voz");
                let moved = snap_to_voice(&mut segments, &voice);
                info!(ajustados = moved, "início/fim das frases alinhados à voz original");
                log_marks("voz (2ª)", &segments);
                for gone in drop_silent_lines(&mut segments, &voice) {
                    // Uma a uma, com o texto: se alguma fala de verdade sair
                    // por engano, dá para ver qual foi.
                    warn!(
                        inicio = format!("{:.1}", gone.start),
                        fim = format!("{:.1}", gone.end),
                        texto = gone.source_text.trim(),
                        "fala descartada: o ator não tem voz neste trecho (texto inventado pelo reconhecimento?)"
                    );
                }
            }
        }
        // Os descartes acima deixam buracos na numeração. O número da fala é
        // o da legenda e o do projeto: tem de ser o mesmo nos dois.
        for (i, s) in segments.iter_mut().enumerate() {
            s.index = i;
        }

        // 3a'. Fala ou canto? ---------------------------------------------------
        let sung = match (self.config.content, separated, &background_path) {
            (ContentMode::Speech, _, _) => 0,
            (mode, true, Some(bg)) => match (AudioBuffer::read_wav(&voice_path), AudioBuffer::read_wav(bg)) {
                (Ok(voice), Ok(background)) => classify_singing(&mut segments, &voice, &background, mode),
                _ => 0,
            },
            // Sem separação não dá para medir; em modo música, assume que é
            // tudo canto (fica legenda + áudio original).
            (ContentMode::Music, _, _) => {
                segments.iter_mut().for_each(|s| s.kind = SegmentKind::Singing);
                segments.len()
            }
            _ => 0,
        };
        if sung > 0 {
            info!(cantados = sung, total = segments.len(), "trechos cantados: voz original mantida, tradução só na legenda");
            report(
                Stage::Transcribe,
                100,
                100,
                &format!("{sung} de {} trechos são canto (voz original mantida)", segments.len()),
            );
        }

        // 3b. Gênero da voz original ------------------------------------------
        if self.config.detect_gender {
            match AudioBuffer::read_wav(&voice_path) {
                Ok(voice) => {
                    estimate_genders(&mut segments, &voice);
                    let (m, f) = segments.iter().fold((0, 0), |(m, f), s| match s.gender {
                        Some(crate::Gender::Male) => (m + 1, f),
                        Some(crate::Gender::Female) => (m, f + 1),
                        None => (m, f),
                    });
                    info!(masculinos = m, femininos = f, "gênero estimado por trecho");
                }
                Err(e) => warn!("sem estimativa de gênero: {e}"),
            }
        }
        self.check_cancel()?;
        Ok(Prepared { segments, voice_path, background_path, separated, ducked, unrecognized })
    }

    /// Etapas 4 a 6: traduz o que ainda não tem tradução, sintetiza (ou
    /// reaproveita) a voz de cada fala, ajusta o tempo e mixa. Chamado direto
    /// com um [`Prepared`] guardado, é a redublagem de um projeto.
    pub fn finish(&self, job: &DubJob, prepared: Prepared, progress: Option<Sender<Progress>>) -> Result<DubOutput> {
        std::fs::create_dir_all(&job.work_dir)?;
        let report = |stage: Stage, done: usize, total: usize, msg: &str| {
            if let Some(p) = &progress {
                let _ = p.send(Progress { stage, done, total, message: msg.to_string() });
            }
        };
        let Prepared { segments, voice_path, background_path, separated, ducked, unrecognized } = prepared;

        // 4. Tradução ║ Síntese (paralelo) -------------------------------------
        let total = segments.len();
        let synth_dir = job.work_dir.join("tts");
        std::fs::create_dir_all(&synth_dir)?;

        let voice_audio = if self.engines.synthesizer.supports_voice_cloning() {
            Some(Arc::new(AudioBuffer::read_wav(&voice_path)?))
        } else {
            None
        };

        if let Some(c) = &job.audio_cache {
            std::fs::create_dir_all(c)?;
        }
        let counts = Arc::new(SynthCounts::default());
        let segments = self.translate_and_synthesize(
            segments,
            &synth_dir,
            job.audio_cache.as_deref(),
            counts.clone(),
            voice_audio,
            &progress,
        )?;
        self.check_cancel()?;
        let (synthesized, reused) = (counts.synthesized.load(Ordering::Relaxed), counts.reused.load(Ordering::Relaxed));
        info!(geradas = synthesized, reaproveitadas = reused, "síntese concluída");
        report(
            Stage::Synthesize,
            total,
            total,
            &if reused > 0 {
                format!("{synthesized} geradas, {reused} reaproveitadas")
            } else {
                "síntese concluída".to_string()
            },
        );
        let project_segments: Vec<Segment> = segments
            .iter()
            .cloned()
            .map(|mut s| {
                s.dubbed_wav = None;
                s
            })
            .collect();
        if self.config.match_voice {
            match_voices(&segments, self.stretcher.as_ref())?;
        }

        // 5. Time-fit + 6. Mixagem ---------------------------------------------
        let original_voice = if separated && segments.iter().any(Segment::is_singing) { Some(voice_path.clone()) } else { None };
        let reference = job.audio_hq.clone().unwrap_or_else(|| job.audio.clone());
        // A voz isolada do ator, para a dublagem seguir o volume de cada fala.
        let actor_voice = (separated && self.config.follow_actor_level).then(|| voice_path.clone());
        let mut output =
            self.fit_and_mix(segments, background_path, original_voice, actor_voice, &reference, ducked, &job.work_dir, &report)?;
        output.project_segments = project_segments;
        output.voice_path = voice_path;
        output.separated = separated;
        output.unrecognized = unrecognized;
        output.synthesized = synthesized;
        output.reused = reused;
        report(Stage::Done, 1, 1, "concluído");
        Ok(output)
    }

    #[allow(clippy::too_many_arguments)]
    fn translate_and_synthesize(
        &self,
        segments: Vec<Segment>,
        synth_dir: &Path,
        audio_cache: Option<&Path>,
        counts: Arc<SynthCounts>,
        voice_audio: Option<Arc<AudioBuffer>>,
        progress: &Option<Sender<Progress>>,
    ) -> Result<Vec<Segment>> {
        let total = segments.len();
        let batch = self.config.translate_batch.max(1);
        // Buffer de 2 lotes: tradução pode correr um pouco à frente da síntese.
        let (tx_translated, rx_translated) = bounded::<Vec<Segment>>(2);
        let (tx_done, rx_done) = bounded::<Result<Segment>>(total.max(1));

        let translator = self.engines.translator.clone();
        let synthesizer = self.engines.synthesizer.clone();
        let cfg = self.config.clone();
        let cancel = self.cancel.clone();
        let progress_t = progress.clone();
        let progress_s = progress.clone();
        let synth_dir = synth_dir.to_path_buf();
        let audio_cache = audio_cache.map(Path::to_path_buf);

        // Worker de tradução (CPU) ------------------------------------------
        let t_handle = thread::Builder::new().name("dub-translate".into()).spawn(move || -> Result<()> {
            let mut done = 0usize;
            for chunk in segments.chunks(batch) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(DubError::Cancelled);
                }
                // Falas que já chegam traduzidas (projeto reaberto, texto
                // revisado à mão) ficam como estão.
                let pending: Vec<usize> = (0..chunk.len()).filter(|i| chunk[*i].target_text.is_none()).collect();
                let from = cfg.source_lang.clone().unwrap_or_else(Lang::en);
                let mut out = chunk.to_vec();
                if !pending.is_empty() {
                    let texts: Vec<&str> = pending.iter().map(|i| chunk[*i].source_text.as_str()).collect();
                    let translated = translator.translate(&texts, &from, &cfg.target_lang)?;
                    if translated.len() != pending.len() {
                        return Err(DubError::EngineFailed {
                            engine: translator.info().name,
                            stage: "translate",
                            message: format!("esperava {} traduções, recebeu {}", pending.len(), translated.len()),
                        });
                    }
                    for (i, t) in pending.iter().zip(translated) {
                        let t = crate::agreement::first_person(&clean_caption_text(&t), out[*i].gender, &cfg.target_lang.0);
                        out[*i].target_text = Some(t);
                    }
                }
                // Tradução que cabe no tempo: frases que ficariam corridas
                // ganham uma segunda tradução, mais curta, em vez de só acelerar.
                let tight: Vec<usize> = pending
                    .iter()
                    .copied()
                    .filter(|i| !out[*i].is_singing() && chars_per_sec(&out[*i]) > cfg.max_chars_per_sec)
                    .collect();
                if !tight.is_empty() {
                    let srcs: Vec<&str> = tight.iter().map(|&i| chunk[i].source_text.as_str()).collect();
                    if let Ok(short) = translator.translate_concise(&srcs, &from, &cfg.target_lang) {
                        let mut swapped = 0;
                        for (&i, t) in tight.iter().zip(short) {
                            let t = crate::agreement::first_person(&clean_caption_text(&t), out[i].gender, &cfg.target_lang.0);
                            let old_len = out[i].target_text.as_deref().map(|x| x.chars().count()).unwrap_or(0);
                            let new_len = t.chars().count();
                            // Mais curta de verdade, mas não um pedaço truncado.
                            if new_len * 100 <= old_len * 92 && new_len * 100 >= old_len * 55 {
                                out[i].target_text = Some(t);
                                swapped += 1;
                            }
                        }
                        if swapped > 0 {
                            info!(apertados = tight.len(), encurtados = swapped, "tradução mais curta para caber no tempo");
                        }
                    }
                }
                done += out.len();
                if let Some(p) = &progress_t {
                    let _ = p.send(Progress { stage: Stage::Translate, done, total, message: String::new() });
                }
                tx_translated.send(out).map_err(|_| DubError::ChannelClosed("translated"))?;
            }
            Ok(())
        })?;

        // Worker de síntese (GPU se houver) --------------------------------
        let cancel_s = self.cancel.clone();
        let cfg_s = self.config.clone();
        let s_handle = thread::Builder::new().name("dub-synth".into()).spawn(move || -> Result<()> {
            let mut done = 0usize;
            let use_ref = synthesizer.supports_voice_cloning();
            let pass_speed = synthesizer.supports_speed();
            for chunk in rx_translated.iter() {
                for mut seg in chunk {
                    if cancel_s.load(Ordering::Relaxed) {
                        return Err(DubError::Cancelled);
                    }
                    // Canto: a tradução fica só na legenda; a voz original volta na mix.
                    if seg.is_singing() {
                        done += 1;
                        if let Some(p) = &progress_s {
                            let _ = p.send(Progress { stage: Stage::Synthesize, done, total, message: String::new() });
                        }
                        tx_done.send(Ok(seg)).map_err(|_| DubError::ChannelClosed("done"))?;
                        continue;
                    }
                    let text = seg.target_text.clone().unwrap_or_default();
                    let result = (|| -> Result<Segment> {
                        // Referência de voz: o próprio trecho original do falante.
                        let ref_path = if use_ref {
                            voice_audio.as_ref().and_then(|va| {
                                let p = synth_dir.join(format!("ref_{:05}.wav", seg.index));
                                slice(va, seg.start, seg.end).write_wav(&p).ok().map(|_| p)
                            })
                        } else {
                            None
                        };
                        // Primeira estimativa de velocidade: proporção de caracteres
                        // (barato e já evita um segundo passe de TTS na maioria dos casos).
                        // Em centésimos: é esse valor que entra na assinatura do
                        // áudio, então é ele, e não um vizinho, que vai à síntese.
                        let speed_hint = if pass_speed { estimate_speed(&seg.source_text, &text, &cfg_s.timing) } else { 1.0 };
                        let speed_hint = (speed_hint * 100.0).round() / 100.0;
                        let p = synth_dir.join(format!("seg_{:05}.wav", seg.index));
                        // Assinatura do áudio: o que a engine diz que o determina
                        // (voz, modelo, revisão) mais texto, idioma e velocidade.
                        let key = synthesizer.fingerprint(&seg).map(|fp| {
                            crate::paths::stable_hash(
                                format!("{fp}\u{1f}{}\u{1f}{:.2}\u{1f}{text}", cfg_s.target_lang, speed_hint).as_bytes(),
                            )
                        });
                        let cached = match (&audio_cache, &key) {
                            (Some(dir), Some(k)) => Some(dir.join(format!("{k}.wav"))),
                            _ => None,
                        };
                        seg.audio_hash = key;
                        if let Some(c) = cached.as_ref().filter(|c| c.is_file()) {
                            std::fs::copy(c, &p)?;
                            counts.reused.fetch_add(1, Ordering::Relaxed);
                        } else {
                            let mut audio = synthesizer.synthesize_segment(
                                &seg,
                                &text,
                                &cfg_s.target_lang,
                                ref_path.as_deref(),
                                speed_hint,
                            )?;
                            // Silêncio no começo do áudio do TTS vira atraso em relação à fala original.
                            audio.trim_silence(0.01, 0.02);
                            audio.write_wav(&p)?;
                            if let Some(c) = &cached {
                                // Grava com outro nome e renomeia: um cache pela
                                // metade (cancelamento, queda) nunca é lido.
                                let tmp = c.with_extension("tmp");
                                audio.write_wav(&tmp)?;
                                std::fs::rename(&tmp, c)?;
                            }
                            counts.synthesized.fetch_add(1, Ordering::Relaxed);
                        }
                        seg.dubbed_wav = Some(p);
                        Ok(seg)
                    })();
                    done += 1;
                    if let Some(p) = &progress_s {
                        let _ = p.send(Progress { stage: Stage::Synthesize, done, total, message: String::new() });
                    }
                    tx_done.send(result).map_err(|_| DubError::ChannelClosed("done"))?;
                }
            }
            Ok(())
        })?;

        // Coleta ------------------------------------------------------------
        let mut out: Vec<Segment> = Vec::with_capacity(total);
        let mut first_err: Option<DubError> = None;
        for r in rx_done.iter() {
            match r {
                Ok(s) => out.push(s),
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                    self.cancel.store(true, Ordering::Relaxed);
                }
            }
            if out.len() + first_err.iter().count() >= total {
                break;
            }
        }
        // Encerra workers (ignora erros de canal fechado após falha).
        let t_res = t_handle.join().map_err(|_| DubError::ChannelClosed("translate thread"))?;
        let s_res = s_handle.join().map_err(|_| DubError::ChannelClosed("synth thread"))?;
        if let Some(e) = first_err {
            return Err(e);
        }
        t_res?;
        s_res?;

        out.sort_by_key(|s| s.index);
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn fit_and_mix(
        &self,
        mut segments: Vec<Segment>,
        background: Option<PathBuf>,
        original_voice: Option<PathBuf>,
        actor_voice: Option<PathBuf>,
        reference: &Path,
        ducked: bool,
        work_dir: &Path,
        report: &dyn Fn(Stage, usize, usize, &str),
    ) -> Result<DubOutput> {
        let sr = self.config.sample_rate;
        let total = segments.len();

        // Carrega as dublagens e mede (trechos cantados não têm dublagem).
        report(Stage::Fit, 0, total, "ajustando tempo");
        let mut dubbed: Vec<Option<AudioBuffer>> = Vec::with_capacity(total);
        for s in &segments {
            if s.is_singing() {
                dubbed.push(None);
                continue;
            }
            let p = s.dubbed_wav.as_ref().ok_or_else(|| DubError::Audio(format!("segmento {} sem áudio", s.index)))?;
            let a = AudioBuffer::read_wav(p)?;
            dubbed.push(Some(resample_if_needed(a, sr)));
        }
        let lens: Vec<f64> = dubbed.iter().map(|a| a.as_ref().map(|a| a.duration()).unwrap_or(0.0)).collect();
        let plans = plan_all(&mut segments, &lens, &self.config.timing);

        // Estica e posiciona.
        let total_len = background
            .as_ref()
            .and_then(|b| AudioBuffer::read_wav(b).ok())
            .map(|b| b.duration())
            .unwrap_or_else(|| segments.last().map(|s| s.end + 2.0).unwrap_or(0.0));
        let mut voice_track = AudioBuffer::silence(sr, total_len);
        // Janelas em que a dublagem realmente soa (com o transbordo), para o
        // ducking seguir a voz e não a marcação do whisper.
        let mut speech_windows: Vec<(f64, f64)> = Vec::new();
        let mut sung_windows: Vec<(f64, f64)> = Vec::new();
        let mut dub_ends: Vec<(usize, f64)> = Vec::new();
        // (início, fim da dublagem, volume da fala do ator, volume da dublada)
        let actor = actor_voice.as_ref().and_then(|p| AudioBuffer::read_wav(p).ok());
        let mut levels: Vec<(f64, f64, f32, f32)> = Vec::new();

        // Estica tudo primeiro: só com a duração final de cada fala dá para
        // decidir onde ela começa sem tocar em cima da vizinha.
        let mut stretched: Vec<Option<AudioBuffer>> = Vec::with_capacity(total);
        for (src, plan) in dubbed.iter().zip(&plans) {
            self.check_cancel()?;
            stretched.push(match src {
                Some(src) if (plan.speed - 1.0).abs() > 0.01 => Some(self.stretcher.stretch(src, plan.speed)?),
                other => other.clone(),
            });
        }
        let starts: Vec<f64> = segments.iter().map(|s| s.start).collect();
        let final_lens: Vec<f64> = stretched.iter().map(|a| a.as_ref().map(|a| a.duration()).unwrap_or(0.0)).collect();
        let placed = crate::timing::place(&starts, &final_lens);

        for (i, (seg, plan)) in segments.iter().zip(&plans).enumerate() {
            self.check_cancel()?;
            let Some(src) = &dubbed[i] else {
                sung_windows.push((seg.start, seg.end));
                info!(
                    index = seg.index,
                    inicio = format!("{:.2}", seg.start),
                    dur = format!("{:.2}", seg.duration()),
                    "canto: voz original mantida"
                );
                report(Stage::Fit, i + 1, total, "");
                continue;
            };
            let a = stretched[i].clone().unwrap_or_else(|| src.clone());
            if plan.overflow > 0.3 {
                warn!(index = seg.index, overflow = plan.overflow, "dublagem transborda além da janela");
            }
            let gain = if seg.overlapped { self.config.voice_gain * self.config.overlap_gain } else { self.config.voice_gain };
            let at = placed[i];
            voice_track.mix_at(&a, at, gain)?;
            speech_windows.push((at, at + a.duration()));
            dub_ends.push((seg.index, at + a.duration()));
            if let Some(actor) = &actor {
                let theirs = rms_of(&slice(actor, seg.start, seg.end).samples);
                levels.push((at, at + a.duration(), theirs, rms_of(&a.samples) * gain));
            }
            // Um log por trecho: é por aqui que se descobre por que um cue saiu
            // mudo, corrido ou atrasado.
            info!(
                index = seg.index,
                inicio = format!("{:.2}", seg.start),
                posto_em = format!("{:.2}", at),
                janela = format!("{:.2}", seg.duration()),
                tts = format!("{:.2}", src.duration()),
                final_ = format!("{:.2}", a.duration()),
                speed = format!("{:.2}", plan.speed),
                transborda = format!("{:.2}", plan.overflow),
                chars = seg.target_text.as_deref().map(|t| t.chars().count()).unwrap_or(0),
                "trecho posicionado"
            );
            debug!(index = seg.index, speed = plan.speed, "segmento posicionado");
            report(Stage::Fit, i + 1, total, "");
        }

        // Tratamento da voz: tira o grave que embola com o baixo da música,
        // realça a presença (3 kHz) e estabiliza o volume com um compressor.
        if self.config.voice_polish && !speech_windows.is_empty() {
            voice_track.highpass(110.0);
            voice_track.peaking_eq(3000.0, 1.0, 3.0);
            voice_track.compress(-24.0, 3.0, 5.0, 120.0);
        }

        // Depois do compressor, que nivelaria tudo de novo: cada fala vai
        // para o volume relativo que tinha na voz do ator.
        let gains = actor_level_gains(&levels);
        if !gains.is_empty() {
            apply_window_gains(&mut voice_track, &gains);
            let (lo, hi) = gains.iter().fold((f32::MAX, f32::MIN), |(lo, hi), g| (lo.min(db(g.2)), hi.max(db(g.2))));
            info!(
                falas = gains.len(),
                de_db = format!("{lo:+.1}"),
                ate_db = format!("{hi:+.1}"),
                "volume de cada fala segue o do ator"
            );
        }

        // Nome provisório: quem conduz o trabalho publica como `voice_dubbed.wav`
        // junto com o projeto, para a trilha nunca ficar à frente do cadastro.
        let voice_wav = work_dir.join(VOICE_TRACK_PENDING);
        {
            // Só a voz, para conferência/edição: pico normalizado num cópia, para
            // não mexer no nível relativo usado na mixagem.
            let mut v = voice_track.clone();
            v.limit_peak(0.95);
            v.write_wav(&voice_wav)?;
        }

        // Mixagem ----------------------------------------------------------
        // O fundo mantém os canais originais (estéreo fica estéreo); a voz
        // dublada entra no centro, igual em todos os canais.
        report(Stage::Mix, 0, 1, "mixando");
        let mixed_wav = work_dir.join("dub_mix.wav");
        // Voz original (isolada) de volta nos trechos cantados.
        let original_voice_buf = match (&original_voice, sung_windows.is_empty()) {
            (Some(p), false) => Some(resample_if_needed(AudioBuffer::read_wav(p)?, sr)),
            _ => None,
        };
        // Fundo já com ducking e ganho, por canal.
        let backgrounds: Vec<AudioBuffer> = match &background {
            Some(bg) => {
                let (bg_sr, bg_chans) = AudioBuffer::read_wav_channels(bg)?;
                bg_chans
                    .into_iter()
                    .map(|ch| {
                        let mut bgb = resample_if_needed(AudioBuffer::new(bg_sr, ch), sr);
                        if ducked {
                            // Sem separação: o original inteiro (com a voz) abaixa bem sob a dublagem.
                            bgb.duck(&speech_windows, self.config.duck_gain, 0.08);
                        } else if self.config.music_duck_gain < 0.999 {
                            // Com separação: o instrumental cede espaço só enquanto a dublagem toca.
                            bgb.duck(&speech_windows, self.config.music_duck_gain, 0.15);
                        }
                        bgb.scale(self.config.background_gain);
                        bgb
                    })
                    .collect()
            }
            None => Vec::new(),
        };

        // Voz × música: a voz dublada precisa ficar `voice_over_music_db` acima
        // do fundo enquanto toca, senão "some" dentro da música.
        let voice_rms = voice_track.rms_in_windows(&speech_windows);
        let bg_rms = backgrounds.iter().map(|b| b.rms_in_windows(&speech_windows)).fold(0.0f32, f32::max);
        // O volume que a voz do ator tinha nas falas dele: a dublagem não
        // fica mais baixa que isso. Só "6 dB acima da música" deixava o
        // diálogo quase 7 dB abaixo do original num filme de música baixa.
        let actor_rms = actor.as_ref().map(|a| {
            let windows: Vec<(f64, f64)> = segments.iter().filter(|s| !s.is_singing()).map(|s| (s.start, s.end)).collect();
            a.rms_in_windows(&windows) * self.config.voice_gain
        });
        let as_actor = actor_rms.filter(|r| *r > 1e-4 && voice_rms > 1e-4).map(|r| r / voice_rms).unwrap_or(0.0);
        if voice_rms > 1e-4 && bg_rms <= 1e-4 && as_actor > 1.0 {
            // Cena sem fundo: não há "voz × música" para acertar, mas a
            // dublagem ainda não pode ficar abaixo da voz do ator.
            voice_track.scale(as_actor.min(8.0));
        }
        if voice_rms > 1e-4 && bg_rms > 1e-4 {
            let before = db(voice_rms) - db(bg_rms);
            let target = self.config.voice_over_music_db;
            let over_music = 10f32.powf((target - before) / 20.0);
            let g = over_music.max(as_actor).clamp(0.25, 8.0);
            voice_track.scale(g);
            let after = before + db(g);
            info!(
                antes_db = format!("{before:+.1}"),
                depois_db = format!("{after:+.1}"),
                alvo_db = format!("{target:+.1}"),
                "voz × fundo nos trechos dublados"
            );
            report(Stage::Mix, 0, 1, &format!("voz {after:+.1} dB acima do fundo (era {before:+.1} dB)"));
        }

        let mut out: Vec<Vec<f32>> = if backgrounds.is_empty() {
            vec![voice_track.samples.clone()]
        } else {
            let mut out: Vec<Vec<f32>> = Vec::with_capacity(backgrounds.len());
            for bgb in &backgrounds {
                let mut mixed = voice_track.clone();
                mixed.mix_at(bgb, 0.0, 1.0)?;
                if let Some(ov) = &original_voice_buf {
                    mixed.mix_windows(ov, &sung_windows, 1.0, 0.05)?;
                }
                out.push(mixed.samples);
            }
            out
        };

        // Volume final: igual ao do original, em vez de "o que sobrou" depois
        // de tirar a voz e escalar pelo pico. Um estouro isolado passa pelo
        // limitador suave sem abaixar o vídeo inteiro.
        if self.config.match_loudness {
            if let Ok((ref_sr, ref_chans)) = AudioBuffer::read_wav_channels(reference) {
                let _ = ref_sr;
                let ref_rms = ref_chans.iter().map(|c| rms_of(c)).fold(0.0f32, f32::max);
                let mix_rms = out.iter().map(|c| rms_of(c)).fold(0.0f32, f32::max);
                if ref_rms > 1e-4 && mix_rms > 1e-4 {
                    let g = (ref_rms / mix_rms).clamp(0.5, 4.0);
                    info!(
                        original_db = format!("{:.1}", db(ref_rms)),
                        mix_db = format!("{:.1}", db(mix_rms)),
                        ganho = format!("{g:.2}"),
                        "volume casado com o original"
                    );
                    for c in &mut out {
                        for v in c.iter_mut() {
                            *v *= g;
                        }
                    }
                }
            }
        }
        // Teto em −1 dBFS (0,89): sem estouro nem distorção ao converter para AAC.
        soft_limit_channels(&mut out, 0.75, 0.89);
        if out.len() == 1 {
            AudioBuffer::new(sr, std::mem::take(&mut out[0])).write_wav(&mixed_wav)?;
        } else {
            AudioBuffer::write_wav_channels(&mixed_wav, sr, &out)?;
        }

        let srt = work_dir.join("dub.srt");
        std::fs::write(&srt, to_srt(&segments))?;
        // Também o texto reconhecido no idioma original, para conferir onde um
        // erro nasceu (ouvido ou tradução).
        let srt_source = work_dir.join("dub.src.srt");
        std::fs::write(&srt_source, to_srt_source(&segments))?;
        report(Stage::Mix, 1, 1, "");

        Ok(DubOutput {
            mixed_wav,
            voice_wav,
            background_wav: background,
            segments,
            srt,
            srt_source,
            project_segments: Vec::new(),
            dub_ends,
            voice_path: PathBuf::new(),
            separated: false,
            ducked,
            unrecognized: Vec::new(),
            synthesized: 0,
            reused: 0,
        })
    }
}

// --- utilitários --------------------------------------------------------------

fn slice(a: &AudioBuffer, start: f64, end: f64) -> AudioBuffer {
    let sr = a.sample_rate as f64;
    let i0 = ((start * sr) as usize).min(a.samples.len());
    let i1 = ((end * sr) as usize).min(a.samples.len());
    AudioBuffer::new(a.sample_rate, a.samples[i0..i1].to_vec())
}

/// Estimativa grosseira: português tem ~20% mais caracteres que inglês para o
/// mesmo conteúdo; se o texto-alvo cresceu mais que isso, pede fala mais rápida.
///
/// Pedir fala mais devagar quando o texto encolhe foi tentado e retirado: a
/// conta por caracteres erra, e a fala que já cabia passava a terminar depois
/// de a boca parar — o tipo de falta de sincronia que mais se nota.
fn estimate_speed(source: &str, target: &str, cfg: &TimingConfig) -> f32 {
    let s = source.chars().count().max(1) as f32;
    let t = target.chars().count().max(1) as f32;
    let ratio = t / (s * 1.2);
    ratio.clamp(1.0, cfg.max_speed)
}

/// Caracteres da tradução por segundo de janela do trecho.
fn chars_per_sec(s: &Segment) -> f32 {
    let chars = s.target_text.as_deref().map(|t| t.chars().count()).unwrap_or(0) as f32;
    chars / (s.duration().max(0.2) as f32)
}

/// Ganho de cada fala para ela ficar, em relação às outras, no volume que
/// tinha na voz do ator. A mediana fica em 0 dB: o volume geral da dublagem
/// continua sendo decidido na mixagem. Limites de −6 a +9 dB, para um
/// sussurro não sumir e um grito não estourar; fala em que o ator quase não
/// tem voz (medida vazia) fica como está.
pub fn actor_level_gains(levels: &[(f64, f64, f32, f32)]) -> Vec<(f64, f64, f32)> {
    let ratios: Vec<Option<f32>> = levels.iter().map(|l| (l.2 > 0.003 && l.3 > 1e-4).then(|| l.2 / l.3)).collect();
    let Some(mid) = median(ratios.iter().flatten().copied().collect()) else { return Vec::new() };
    if ratios.iter().flatten().count() < 2 {
        return Vec::new(); // uma fala só não tem "em relação às outras"
    }
    levels.iter().zip(&ratios).map(|(l, r)| (l.0, l.1, r.map(|r| (r / mid).clamp(0.5, 2.82)).unwrap_or(1.0))).collect()
}

/// Aplica um ganho por janela, com rampas de 20 ms nas bordas.
///
/// Onde duas falas se sobrepõem (a dublagem de uma invade o começo da
/// seguinte) a trilha já está somada e não dá para separar as duas: vale o
/// ganho da que começa depois. Multiplicar os dois dava até +18 dB ali.
fn apply_window_gains(track: &mut AudioBuffer, gains: &[(f64, f64, f32)]) {
    let sr = track.sample_rate as f64;
    let ramp = (0.02 * sr) as usize;
    let mut curve = vec![1.0f32; track.samples.len()];
    let mut ordered: Vec<&(f64, f64, f32)> = gains.iter().collect();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (start, end, gain) in ordered {
        let (a, b) = (((start * sr) as usize).min(curve.len()), ((end * sr) as usize).min(curve.len()));
        let len = b.saturating_sub(a);
        for (k, c) in curve[a..a + len].iter_mut().enumerate() {
            let edge = k.min(len - 1 - k);
            let w = if ramp > 0 && edge < ramp { edge as f32 / ramp as f32 } else { 1.0 };
            // A rampa parte do ganho que já estava ali, não de 1,0.
            *c += (gain - *c) * w;
        }
    }
    for (v, c) in track.samples.iter_mut().zip(curve) {
        *v *= c;
    }
}

fn db(x: f32) -> f32 {
    20.0 * (x.max(1e-9)).log10()
}

/// Marca como canto os trechos em que a música (fundo separado) é tão alta
/// quanto a voz. Devolve quantos foram marcados.
///
/// Por trecho mede `fundo_rms / voz_rms`. Em [`ContentMode::Auto`], um trecho
/// é canto se a relação passa de 0,8 **e** o vídeo como um todo é musical
/// (pelo menos 40% do tempo falado com música alta) — uma entrevista com
/// trilha de fundo num trecho só não vira "música". Em [`ContentMode::Music`]
/// basta a relação passar de 0,35: só fala claramente a seco é dublada.
pub fn classify_singing(segments: &mut [Segment], voice: &AudioBuffer, background: &AudioBuffer, mode: ContentMode) -> usize {
    if segments.is_empty() || mode == ContentMode::Speech {
        return 0;
    }
    let ratios: Vec<f32> = segments
        .iter()
        .map(|s| {
            let v = voice.slice_seconds(s.start, s.end).rms();
            let b = background.slice_seconds(s.start, s.end).rms();
            if v < 1e-4 {
                // Voz isolada praticamente muda: não há o que dublar nem manter.
                return 0.0;
            }
            b / v
        })
        .collect();
    let threshold = match mode {
        ContentMode::Music => 0.35,
        _ => 0.8,
    };
    if mode == ContentMode::Auto {
        let total: f64 = segments.iter().map(Segment::duration).sum::<f64>().max(1e-3);
        let musical: f64 = segments.iter().zip(&ratios).filter(|(_, r)| **r > threshold).map(|(s, _)| s.duration()).sum();
        if musical / total < 0.4 {
            debug!(fracao = musical / total, "vídeo tratado como fala");
            return 0;
        }
        // Música alta não basta: em jogo e filme a trilha e os efeitos cobrem o
        // diálogo o tempo todo. Só é "vídeo musical" se a própria voz canta —
        // notas sustentadas em boa parte do tempo com voz.
        let sung: f64 = segments
            .iter()
            .filter(|s| voice.slice_seconds(s.start, s.end).sustained_ratio().map(|r| r >= 0.12).unwrap_or(false))
            .map(Segment::duration)
            .sum();
        if sung / total < 0.35 {
            info!(
                fracao_cantada = format!("{:.2}", sung / total),
                "fundo alto, mas a voz é falada (jogo/filme): todos os trechos serão dublados"
            );
            return 0;
        }
    }
    let mut n = 0;
    for (s, r) in segments.iter_mut().zip(&ratios) {
        if *r > threshold {
            s.kind = SegmentKind::Singing;
            n += 1;
        } else {
            s.kind = SegmentKind::Speech;
        }
    }
    n
}

/// Reamostragem linear simples para alinhar sample rate antes da mixagem.
/// Trecho "fantasma": o whisper às vezes devolve um "E-" ou um "." de 2 s em
/// cima de música. Sem letras suficientes ou curto demais, não vira dublagem.
/// Marcas de tempo depois de cada etapa, no nível de depuração: é por aqui
/// que se descobre qual etapa tirou uma fala do lugar.
fn log_marks(step: &str, segments: &[Segment]) {
    if tracing::enabled!(tracing::Level::DEBUG) {
        let marks: Vec<String> = segments.iter().map(|s| format!("{:.2}-{:.2}", s.start, s.end)).collect();
        debug!(etapa = step, marcas = marks.join(" "), "marcas de tempo");
    }
}

/// Tira as falas em que o ator não fala: o reconhecimento às vezes inventa
/// um "Thank you." em cima de música ou silêncio, e a dublagem dizia
/// "Obrigado." onde ninguém abre a boca (e gastava uma voz do elenco com um
/// personagem que não existe).
///
/// O nível de cada fala é o dos seus trechos mais fortes; a referência é a
/// mediana das falas. Conta como voz o que passa de 15 dB abaixo dela. Sai a
/// fala de 2 s ou mais em que a voz ocupa menos de 8% da duração. Fala curta
/// nunca sai por aqui: no Borderlands um "you did?" de 0,46 s, dito baixo,
/// caía na regra, e perder uma fala de verdade é pior que manter uma
/// inventada. Precisa de três falas para ter referência e nunca tira todas.
pub fn drop_silent_lines(segments: &mut Vec<Segment>, voice: &AudioBuffer) -> Vec<Segment> {
    let frame = 0.02;
    let n = (frame * voice.sample_rate as f64) as usize;
    if segments.len() < 3 || n == 0 {
        return Vec::new();
    }
    let frames_of = |s: &Segment| -> Vec<f32> { slice(voice, s.start, s.end).samples.chunks(n).map(rms_of).collect() };
    let all: Vec<Vec<f32>> = segments.iter().map(frames_of).collect();
    let level = |f: &Vec<f32>| {
        let mut v = f.clone();
        v.sort_by(f32::total_cmp);
        v.get(v.len() * 3 / 4).copied().unwrap_or(0.0)
    };
    let Some(reference) = median(all.iter().map(level).collect()) else { return Vec::new() };
    if reference < 1e-4 {
        return Vec::new();
    }
    let thr = reference * 0.178;
    let silent: Vec<bool> = segments
        .iter()
        .zip(&all)
        .map(|(s, f)| {
            let active = f.iter().filter(|v| **v > thr).count() as f64 * frame;
            let secs = s.end - s.start;
            secs >= 2.0 && active < 0.08 * secs
        })
        .collect();
    let gone = silent.iter().filter(|x| **x).count();
    if gone == 0 || gone == segments.len() {
        return Vec::new();
    }
    let (dropped, kept): (Vec<_>, Vec<_>) = std::mem::take(segments).into_iter().zip(silent).partition(|(_, s)| *s);
    *segments = kept.into_iter().map(|(s, _)| s).collect();
    dropped.into_iter().map(|(s, _)| s).collect()
}

fn is_ghost(s: &Segment) -> bool {
    let letters = s.source_text.chars().filter(|c| c.is_alphanumeric()).count();
    letters < 3 || (s.end - s.start) < 0.25
}

/// Entre duas falas coladas, leva a fronteira para a pausa da voz.
///
/// O reconhecimento acerta as palavras, mas erra em até um segundo o instante
/// em que uma fala acaba e a outra começa: põe a fronteira no meio da segunda
/// fala, e a dublagem dela começa atrasada enquanto a da primeira ainda fala
/// por cima da pausa do ator. Quando há uma pausa clara (0,35 s ou mais) a até
/// 1,5 s da fronteira, a primeira fala termina onde a pausa começa e a segunda
/// começa onde ela termina. Devolve quantas fronteiras mudaram.
pub fn align_boundaries_to_pauses(segments: &mut [Segment], voice: &AudioBuffer) -> usize {
    let sr = voice.sample_rate as f64;
    let frame = 0.02;
    let n = (frame * sr) as usize;
    if n == 0 || voice.samples.len() < n * 10 {
        return 0;
    }
    let frames = voice.samples.len() / n;
    let rms: Vec<f32> = (0..frames)
        .map(|i| {
            let x = &voice.samples[i * n..(i + 1) * n];
            (x.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt()
        })
        .collect();
    let idx_of = |t: f64| ((t / frame).floor().max(0.0) as usize).min(frames.saturating_sub(1));
    let mut moved = 0;
    for i in 1..segments.len() {
        let (prev, next) = (segments[i - 1].clone(), segments[i].clone());
        let boundary = prev.end;
        if next.start - prev.end > 0.3 || prev.is_singing() || next.is_singing() {
            continue; // já há uma pausa marcada entre as duas, ou é canto
        }
        // Procura só dentro das duas falas, deixando 0,3 s para cada uma.
        let (lo, hi) = (idx_of((boundary - 1.5).max(prev.start + 0.3)), idx_of((boundary + 1.5).min(next.end - 0.3)));
        if hi <= lo + 2 {
            continue;
        }
        let (a, b) = (idx_of(prev.start), idx_of(next.end));
        let peak = rms[a..=b].iter().cloned().fold(0.0f32, f32::max);
        if peak < 0.02 {
            continue;
        }
        let thr = (peak * 0.1).max(0.008);
        // A pausa mais longa na vizinhança da fronteira.
        let mut best: Option<(usize, usize)> = None;
        let mut run: Option<usize> = None;
        for (k, level) in rms.iter().enumerate().take(hi + 1).skip(lo) {
            match (*level <= thr, run) {
                (true, None) => run = Some(k),
                (false, Some(s)) => {
                    if best.is_none_or(|(bs, be)| k - s > be - bs) {
                        best = Some((s, k));
                    }
                    run = None;
                }
                _ => {}
            }
        }
        if let Some(s) = run {
            if best.is_none_or(|(bs, be)| hi + 1 - s > be - bs) {
                best = Some((s, hi + 1));
            }
        }
        let Some((mut s, mut e)) = best else { continue };
        // A pausa pode continuar para fora da vizinhança procurada: vai até
        // as bordas de verdade, sem sair das duas falas.
        let (floor, ceil) = (idx_of(prev.start + 0.3), idx_of(next.end - 0.3));
        while s > floor && rms[s - 1] <= thr {
            s -= 1;
        }
        while e < ceil && rms[e] <= thr {
            e += 1;
        }
        // Silêncio que vai até o fim da segunda fala (ou vem desde o começo
        // da primeira) não é pausa entre as duas: é a sobra da marca. Tratá-lo
        // como pausa dava a voz inteira para uma fala e deixava a outra
        // dublada no silêncio.
        let voice_after = rms[e.min(frames - 1)..=idx_of(next.end)].iter().any(|v| *v > thr);
        let voice_before = rms[idx_of(prev.start)..s.max(1)].iter().any(|v| *v > thr);
        if !voice_after || !voice_before {
            continue;
        }
        let (pause_start, pause_end) = (s as f64 * frame, e as f64 * frame);
        // Entre duas frases (a primeira fecha com ponto) uma pausa curta já
        // é a troca de frase; no meio de uma frase só vale uma pausa longa.
        let closed = matches!(prev.source_text.trim_end().chars().last(), Some('.' | '!' | '?' | '…'));
        // A pausa curta só vale se for silêncio de verdade (5% do pico): numa
        // voz baixa com resto de música, uma queda de volume no meio da frase
        // passava por pausa e a fronteira ia parar mais de um segundo adiante.
        let deep = rms[s..e].split(|v| *v > peak * 0.05).map(|run| run.len()).max().unwrap_or(0) as f64 * frame;
        let min_pause = if closed && deep >= 0.2 - 1e-9 { 0.2 } else { 0.35 };
        if pause_end - pause_start < min_pause - 1e-9 || (pause_start..=pause_end).contains(&boundary) {
            continue; // sem pausa clara, ou a fronteira já está nela
        }
        segments[i - 1].end = pause_start.max(prev.start + 0.3);
        segments[i].start = pause_end.min(next.end - 0.3);
        moved += 1;
    }
    moved
}

/// Ajusta `start`/`end` de cada trecho à energia da voz isolada: o início vai
/// para o primeiro quadro com voz perto da marca do whisper, o fim para o
/// último. Nunca invade o trecho vizinho. Devolve quantos trechos mudaram.
pub fn snap_to_voice(segments: &mut [Segment], voice: &AudioBuffer) -> usize {
    let sr = voice.sample_rate as f64;
    let frame = 0.02; // 20 ms
    let n = (frame * sr) as usize;
    if n == 0 || voice.samples.len() < n * 10 {
        return 0;
    }
    let frames = voice.samples.len() / n;
    let rms: Vec<f32> = (0..frames)
        .map(|i| {
            let x = &voice.samples[i * n..(i + 1) * n];
            (x.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt()
        })
        .collect();
    let t_of = |i: usize| i as f64 * frame;
    let idx_of = |t: f64| ((t / frame).floor().max(0.0) as usize).min(frames.saturating_sub(1));
    let mut moved = 0;
    let len = segments.len();
    for i in 0..len {
        let (start, end) = (segments[i].start, segments[i].end);
        let prev_end = if i > 0 { segments[i - 1].end } else { 0.0 };
        let next_start = segments.get(i + 1).map(|s| s.start).unwrap_or(f64::MAX);
        // Limiar relativo ao pico de voz na janela do trecho (com folga).
        // O último quadro da janela fica antes do início da fala seguinte:
        // incluí-lo fazia o fim desta fala "achar voz" no começo da próxima.
        let (a, b) = (idx_of((start - 0.6).max(prev_end)), idx_of((end + 0.6).min(next_start - frame)).max(idx_of(start)));
        if b <= a + 2 {
            continue;
        }
        // Trecho longo que não fecha a frase e não tem voz antes do seu fim:
        // o reconhecimento esticou a marca para trás e a fala está colada no
        // trecho seguinte. Encosta nele, para a frase ser juntada de novo em
        // vez de ser dublada no vazio.
        let open = !matches!(segments[i].source_text.trim_end().chars().last(), Some('.' | '!' | '?' | '…'));
        let stretched_back = open && end - start > 2.0 && next_start - end <= 0.5;
        let peak = rms[a..=b].iter().cloned().fold(0.0f32, f32::max);
        if peak < 0.02 {
            if stretched_back {
                segments[i].start = end - 0.3;
                moved += 1;
            }
            continue; // sem voz audível: o resto fica como está
        }
        let thr = (peak * 0.15).max(0.012);
        // Início. Se a marca já cai dentro de voz, recua até onde esse bloco
        // de voz começa (no máximo até `a`). Se cai em silêncio, avança até a
        // primeira voz. Procurar "a primeira voz desde 0,6 s antes" pegava o
        // fim da fala do personagem anterior, e a dublagem deste começava
        // meio segundo antes de ele abrir a boca.
        let s_hi = idx_of((start + 1.2).min(end));
        let last_start = idx_of((end - 0.3).max(start));
        let s0 = idx_of(start).clamp(a, b);
        let found = if rms[s0] > thr {
            let mut k = s0;
            while k > a && rms[k - 1] > thr {
                k -= 1;
            }
            Some(k)
        } else {
            (s0..=s_hi.max(s0)).find(|&k| rms[k] > thr).or_else(|| (s_hi..=last_start.max(s_hi)).find(|&k| rms[k] > thr))
        };
        if found.is_none() && stretched_back {
            segments[i].start = end - 0.3;
            moved += 1;
            continue;
        }
        let new_start = found.map(t_of).unwrap_or(start);
        // Fim: último quadro acima do limiar entre (end − 1,5 s) e (end + 0,6 s).
        let e_lo = idx_of((end - 1.5).max(new_start + 0.3));
        let new_end = (e_lo..=b).rev().find(|&k| rms[k] > thr).map(|k| t_of(k + 1)).unwrap_or(end);
        let new_start = new_start.max(prev_end);
        let new_end = new_end.min(next_start).max(new_start + 0.3);
        if (new_start - start).abs() > 0.05 || (new_end - end).abs() > 0.05 {
            moved += 1;
        }
        segments[i].start = new_start;
        segments[i].end = new_end;
    }
    moved
}

/// Sem diarização, cria no máximo dois "falantes": voz masculina e voz
/// feminina. Agrupar por faixas de tom mais finas fazia um único personagem
/// (um narrador que sobe e desce o tom) sair com duas vozes diferentes.
/// O gênero minoritário só vira um falante próprio se tiver pelo menos 3
/// trechos e 20% do tempo com tom medido; abaixo disso é ruído de medição
/// (música por baixo, grito, sussurro) e tudo fica com a voz majoritária.
fn cluster_by_pitch(segments: &mut [Segment], f0s: &[Option<f32>]) {
    let mut dur = [0.0f64; 2]; // [masc, fem]
    let mut count = [0usize; 2];
    for (s, f) in segments.iter().zip(f0s) {
        if let Some(f) = f {
            let k = if crate::Gender::from_f0(*f) == crate::Gender::Female { 1 } else { 0 };
            dur[k] += s.duration();
            count[k] += 1;
        }
    }
    let total = (dur[0] + dur[1]).max(1e-6);
    let major = if dur[1] > dur[0] { 1 } else { 0 };
    let minor = 1 - major;
    // Além disso os dois grupos precisam ser mesmo duas vozes: um narrador em
    // torno de 155 Hz fica metade de cada lado do corte de 165 Hz, mas as
    // medianas dos dois lados ficam coladas. Homem e mulher distam ≥ 30%.
    let median_of = |k: usize| -> f32 {
        let mut v: Vec<f32> =
            f0s.iter().flatten().copied().filter(|f| (crate::Gender::from_f0(*f) == crate::Gender::Female) == (k == 1)).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if v.is_empty() {
            0.0
        } else {
            v[v.len() / 2]
        }
    };
    let apart = median_of(0) > 0.0 && median_of(1) / median_of(0) >= 1.3;
    let two_voices = count[minor] >= 3 && dur[minor] / total >= 0.2 && apart;
    let name = |k: usize| if k == 1 { "voz-feminina" } else { "voz-masculina" };
    let mut last = major;
    for (s, f) in segments.iter_mut().zip(f0s) {
        let k = match f {
            Some(f) if two_voices => {
                if crate::Gender::from_f0(*f) == crate::Gender::Female {
                    1
                } else {
                    0
                }
            }
            Some(_) => major,
            None => last,
        };
        last = k;
        s.speaker = Some(Speaker(name(k).into()));
    }
}

/// Contagem de falas geradas e reaproveitadas na síntese.
#[derive(Default)]
struct SynthCounts {
    synthesized: std::sync::atomic::AtomicUsize,
    reused: std::sync::atomic::AtomicUsize,
}

/// Correções absolutas sobre o TTS bruto, sem alterar o cache de síntese.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VoiceTuning {
    pub semitones: f32,
    pub tilt: f32,
    pub bass_db: f32,
    pub speed: f32,
}

impl VoiceTuning {
    pub fn valid(self) -> bool {
        (-4.0..=4.0).contains(&self.semitones)
            && (-0.5..=0.5).contains(&self.tilt)
            && (-3.0..=3.0).contains(&self.bass_db)
            && (0.95..=1.05).contains(&self.speed)
    }
}

/// Ajuste de voz de um personagem: o mesmo para todas as falas dele.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceFit {
    /// Razão de tom (1.0 = sem mudança), limitada a ±4 semitons.
    pub pitch: f32,
    /// Inclinação do espectro (0.0 = sem mudança).
    pub tilt: f32,
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(v[v.len() / 2])
}

/// Calcula o ajuste de um personagem a partir das medianas das suas falas:
/// `targets` são (f0, brilho) da voz original e `dubbed` os da dublagem.
///
/// Um ajuste por fala faria cada frase receber um deslocamento diferente — a
/// entonação natural do TTS varia de frase para frase — e, como o deslocamento
/// de tom leva junto o timbre, a mesma voz soaria como pessoas diferentes.
pub fn voice_fit(targets: &[(Option<f32>, Option<f32>)], dubbed: &[(Option<f32>, Option<f32>)]) -> VoiceFit {
    voice_fit_within(targets, dubbed, (-4.0, 4.0))
}

/// O ajuste que a dublagem aplica sozinha: o de [`voice_fit`], mas sem deixar a
/// voz sair do que soa natural para ela.
///
/// O tom do original inclui a emoção da cena: um homem discutindo fala a
/// 260 Hz. Subir uma voz masculina 4 semitons atrás dele a deixa fina e em
/// cima da voz feminina da mesma cena — as duas ficam difíceis de distinguir.
/// Por isso a voz nunca anda na direção do outro gênero, e anda pouco na
/// direção do seu: quem diferencia os personagens é a voz escolhida, não o
/// deslocamento.
pub fn natural_voice_fit(
    targets: &[(Option<f32>, Option<f32>)],
    dubbed: &[(Option<f32>, Option<f32>)],
    gender: Option<crate::Gender>,
) -> VoiceFit {
    let limits = match gender {
        Some(crate::Gender::Male) => (-2.0, 0.0),
        Some(crate::Gender::Female) => (0.0, 2.0),
        None => (-1.5, 1.5),
    };
    voice_fit_within(targets, dubbed, limits)
}

fn voice_fit_within(
    targets: &[(Option<f32>, Option<f32>)],
    dubbed: &[(Option<f32>, Option<f32>)],
    (down, up): (f32, f32),
) -> VoiceFit {
    let f0_t = median(targets.iter().filter_map(|t| t.0).collect());
    let f0_d = median(dubbed.iter().filter_map(|t| t.0).collect());
    let br_t = median(targets.iter().filter_map(|t| t.1).collect());
    let br_d = median(dubbed.iter().filter_map(|t| t.1).collect());
    let pitch = match (f0_t, f0_d) {
        (Some(t), Some(d)) if d > 0.0 => {
            let r = (t / d).clamp(2.0_f32.powf(down / 12.0), 2.0_f32.powf(up / 12.0));
            if (r - 1.0).abs() > 0.03 {
                r
            } else {
                1.0
            }
        }
        _ => 1.0,
    };
    let tilt = match (br_t, br_d) {
        (Some(t), Some(d)) if d > 1e-4 && t > 0.0 => ((t / d).ln() * 0.5).clamp(-0.5, 0.5),
        _ => 0.0,
    };
    VoiceFit { pitch, tilt }
}

/// Aproxima a dublagem da voz original: desloca o tom e inclina o espectro na
/// direção do original, com **um ajuste por personagem** (falante da
/// diarização; sem ela, por gênero, que é como as vozes são escolhidas).
pub fn match_voices(segments: &[Segment], stretcher: &dyn Stretcher) -> Result<()> {
    use std::collections::BTreeMap;
    let key = |s: &Segment| match (&s.speaker, s.gender) {
        (Some(spk), _) => format!("s:{}", spk.0),
        (None, Some(g)) => format!("g:{g:?}"),
        (None, None) => "?".to_string(),
    };
    let mut groups: BTreeMap<String, Vec<(usize, AudioBuffer)>> = BTreeMap::new();
    for (i, s) in segments.iter().enumerate() {
        if s.is_singing() {
            continue;
        }
        if let Some(p) = &s.dubbed_wav {
            groups.entry(key(s)).or_default().push((i, AudioBuffer::read_wav(p)?));
        }
    }
    for (who, items) in groups {
        let targets: Vec<_> = items.iter().map(|(i, _)| (segments[*i].f0_hz, segments[*i].brightness)).collect();
        let dubbed: Vec<_> = items.iter().map(|(_, a)| (a.median_f0(), a.brightness())).collect();
        let tuning = segments[items[0].0].tuning;
        let fit = match tuning {
            Some(t) if t.valid() => VoiceFit { pitch: 2.0_f32.powf(t.semitones / 12.0), tilt: t.tilt },
            Some(_) => return Err(DubError::Audio("ajuste vocal fora dos limites".into())),
            None => natural_voice_fit(&targets, &dubbed, segments[items[0].0].gender),
        };
        let bass = tuning.map_or(0.0, |t| t.bass_db);
        info!(
            personagem = %who,
            falas = items.len(),
            tom = %format!("{:+.1} st", 12.0 * fit.pitch.log2()),
            inclinacao = %format!("{:+.2}", fit.tilt),
            "voz ajustada ao original (igual em todas as falas do personagem)"
        );
        if fit.pitch == 1.0 && fit.tilt == 0.0 && bass == 0.0 {
            continue;
        }
        for (i, mut audio) in items {
            if fit.pitch != 1.0 {
                audio = audio.pitch_shifted(fit.pitch, stretcher)?;
            }
            if fit.tilt != 0.0 {
                audio.tilt(fit.tilt);
            }
            audio.peaking_eq(160.0, 0.8, bass);
            if let Some(p) = &segments[i].dubbed_wav {
                audio.write_wav(p)?;
            }
        }
    }
    Ok(())
}

/// Estima o gênero de cada segmento pelo f0 do trecho na voz isolada. Com
/// diarização, cada falante recebe o voto majoritário (ponderado pela
/// duração) dos seus trechos, para a voz não trocar no meio de uma fala.
pub fn estimate_genders(segments: &mut [Segment], voice: &AudioBuffer) {
    use std::collections::HashMap;
    let mut per_seg: Vec<Option<f32>> = Vec::with_capacity(segments.len());
    let mut frames: Vec<Vec<f32>> = Vec::with_capacity(segments.len());
    for s in segments.iter_mut() {
        let piece = voice.slice_seconds(s.start, s.end);
        let mut f = piece.f0_frames();
        f.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let f0 = if f.len() >= 5 { Some(f[f.len() / 2]) } else { None };
        s.f0_hz = f0;
        s.brightness = piece.brightness();
        per_seg.push(f0);
        frames.push(f);
    }
    // Sem diarização: no máximo uma voz masculina e uma feminina.
    if segments.iter().all(|s| s.speaker.is_none()) {
        cluster_by_pitch(segments, &per_seg);
    }
    // Voto por falante: soma de durações por gênero.
    let mut votes: HashMap<String, (f64, f64)> = HashMap::new(); // (masc, fem)
    for (s, f0) in segments.iter().zip(&per_seg) {
        if let (Some(spk), Some(f0)) = (&s.speaker, f0) {
            let e = votes.entry(spk.0.clone()).or_default();
            match crate::Gender::from_f0(*f0) {
                crate::Gender::Male => e.0 += s.end - s.start,
                crate::Gender::Female => e.1 += s.end - s.start,
            }
        }
    }
    // Sem diarização: voto global, usado só onde o trecho não deu f0.
    let global = {
        let (m, f) = segments.iter().zip(&per_seg).fold((0.0, 0.0), |(m, f), (s, f0)| match f0.map(crate::Gender::from_f0) {
            Some(crate::Gender::Male) => (m + (s.end - s.start), f),
            Some(crate::Gender::Female) => (m, f + (s.end - s.start)),
            None => (m, f),
        });
        if m + f > 0.0 {
            Some(if f > m { crate::Gender::Female } else { crate::Gender::Male })
        } else {
            None
        }
    };
    // Gênero por falante pelo piso do tom de todas as falas dele juntas: mais
    // firme que o voto pela mediana de cada trecho (ver `Gender::from_low_f0`).
    let mut pooled: HashMap<String, Vec<f32>> = HashMap::new();
    for (s, f) in segments.iter().zip(&frames) {
        if let Some(spk) = &s.speaker {
            pooled.entry(spk.0.clone()).or_default().extend_from_slice(f);
        }
    }
    // Quando a identificação de falantes mediu o timbre do falante inteiro,
    // é ele que decide: o tom engana com vozes exaltadas (um homem gritando
    // fala tão agudo quanto uma mulher). O tom só se impõe nos extremos, onde
    // não há dúvida.
    let by_timbre: HashMap<String, f32> =
        segments.iter().filter_map(|s| Some((s.speaker.as_ref()?.0.clone(), s.voice_gender?))).collect();
    let mut by_floor: HashMap<String, crate::Gender> = pooled
        .into_iter()
        .filter(|(_, v)| v.len() >= 20)
        .map(|(k, mut v)| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let floor = v[v.len() / 10];
            let gender = gender_from(floor, by_timbre.get(&k).copied());
            (k, gender)
        })
        .collect();
    // Falante com timbre medido mas sem tom suficiente (falas curtas, voz
    // rouca): o timbre decide sozinho, em vez de cair no palpite por trecho.
    for (k, t) in &by_timbre {
        by_floor.entry(k.clone()).or_insert(if *t < 0.0 { crate::Gender::Male } else { crate::Gender::Female });
    }
    // Tom por falante (mediana), para a voz não oscilar trecho a trecho.
    let mut spk_f0: HashMap<String, Vec<f32>> = HashMap::new();
    for (s, f0) in segments.iter().zip(&per_seg) {
        if let (Some(spk), Some(f0)) = (&s.speaker, f0) {
            spk_f0.entry(spk.0.clone()).or_default().push(*f0);
        }
    }
    let spk_median: HashMap<String, f32> = spk_f0
        .into_iter()
        .map(|(k, mut v)| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            (k, v[v.len() / 2])
        })
        .collect();
    for s in segments.iter_mut() {
        if let Some(spk) = &s.speaker {
            if let Some(m) = spk_median.get(&spk.0) {
                s.f0_hz = Some(*m);
            }
        }
    }
    for (s, f0) in segments.iter_mut().zip(&per_seg) {
        if let Some(g) = s.speaker.as_ref().and_then(|spk| by_floor.get(&spk.0)) {
            s.gender = Some(*g);
            continue;
        }
        s.gender = match (&s.speaker, f0) {
            (Some(spk), _) if votes.get(&spk.0).map(|(m, f)| m + f > 0.0).unwrap_or(false) => {
                let (m, f) = votes[&spk.0];
                Some(if f > m { crate::Gender::Female } else { crate::Gender::Male })
            }
            (_, Some(f0)) => Some(crate::Gender::from_f0(*f0)),
            _ => global,
        };
    }
}

/// Gênero de um falante a partir do piso do tom e, quando existe, da leitura
/// do timbre (negativo masculino, positivo feminino).
pub fn gender_from(pitch_floor_hz: f32, timbre: Option<f32>) -> crate::Gender {
    // Piso abaixo de 105 Hz só voz masculina alcança; acima de 240 Hz, só
    // feminina ou infantil.
    match timbre {
        Some(_) if pitch_floor_hz < 105.0 => crate::Gender::Male,
        Some(_) if pitch_floor_hz > 240.0 => crate::Gender::Female,
        Some(t) if t < 0.0 => crate::Gender::Male,
        Some(_) => crate::Gender::Female,
        None => crate::Gender::from_low_f0(pitch_floor_hz),
    }
}

fn resample_if_needed(a: AudioBuffer, target_sr: u32) -> AudioBuffer {
    if a.sample_rate == target_sr {
        return a;
    }
    a.resampled(target_sr)
}

fn srt_time(t: f64) -> String {
    let ms = (t * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000)
}

pub fn to_srt(segments: &[Segment]) -> String {
    srt_with(segments, |s| s.target_text.as_deref().unwrap_or(&s.source_text))
}

/// SRT com o texto reconhecido no idioma original.
pub fn to_srt_source(segments: &[Segment]) -> String {
    srt_with(segments, |s| s.source_text.as_str())
}

fn srt_with<'a>(segments: &'a [Segment], text: impl Fn(&'a Segment) -> &'a str) -> String {
    let mut out = String::new();
    // O número é o da fala no projeto (`dub project assign 6 …`), que não
    // muda quando outra fala é tirada.
    for s in segments {
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", s.index + 1, srt_time(s.start), srt_time(s.end), text(s)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_fit_is_one_adjustment_for_the_whole_character() {
        // O TTS varia a entonação frase a frase (126–176 Hz); o personagem
        // original fica perto de 150 Hz. O ajuste sai das medianas: nenhuma
        // frase é puxada sozinha para o alvo.
        let targets = vec![(Some(150.0), Some(0.2)); 5];
        let dubbed: Vec<_> = [168.0, 142.0, 176.0, 134.0, 150.0].iter().map(|f| (Some(*f), Some(0.2))).collect();
        let fit = voice_fit(&targets, &dubbed);
        assert_eq!(fit, VoiceFit { pitch: 1.0, tilt: 0.0 });
        // Voz bem mais grave que o original: sobe, limitado a 4 semitons.
        let low: Vec<_> = [100.0, 96.0, 104.0].iter().map(|f| (Some(*f), None)).collect();
        let fit = voice_fit(&[(Some(150.0), None); 3], &low);
        assert!((fit.pitch - 1.26).abs() < 1e-3);
        // Sem medida de tom, nada muda.
        assert_eq!(voice_fit(&[(None, None)], &[(None, None)]).pitch, 1.0);
    }

    #[test]
    fn o_ajuste_automatico_nao_afina_a_voz_atras_da_emocao_do_original() {
        use crate::Gender::{Female, Male};
        let st = |fit: VoiceFit| 12.0 * fit.pitch.log2();
        let dub = |hz: f32| vec![(Some(hz), None); 3];
        // Homem exaltado a 262 Hz, voz masculina a 164 Hz: pedia +8 semitons
        // e não sobe nada.
        assert_eq!(natural_voice_fit(&dub(262.0), &dub(164.0), Some(Male)).pitch, 1.0);
        // Mulher a 356 Hz, voz feminina a 180 Hz: sobe, mas só 2 semitons.
        assert!((st(natural_voice_fit(&dub(356.0), &dub(180.0), Some(Female))) - 2.0).abs() < 1e-3);
        // Homem grave a 113 Hz, voz a 168 Hz: desce até 2 semitons.
        assert!((st(natural_voice_fit(&dub(113.0), &dub(168.0), Some(Male))) + 2.0).abs() < 1e-3);
        // Já perto (155 contra 154 Hz): nada muda, como no trecho de referência.
        assert_eq!(natural_voice_fit(&dub(155.0), &dub(154.0), Some(Male)).pitch, 1.0);
        // O ajuste manual (`tune`) continua com a faixa inteira.
        assert!((st(voice_fit(&dub(262.0), &dub(164.0))) - 4.0).abs() < 0.02);
    }

    #[test]
    fn o_fim_nao_pega_o_comeco_da_fala_seguinte() {
        // Fala A de 1,0 a 3,0 s marcada até 3,5 s; a fala B começa em 3,5 s.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 7];
        let mut seed = 13u32;
        for (i, v) in samples.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (1.0..3.0).contains(&t) || (3.5..6.0).contains(&t) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
            }
        }
        let voice = AudioBuffer::new(sr, samples);
        let mut segs = vec![Segment::new(0, 1.0, 3.5, "A."), Segment::new(1, 3.5, 6.0, "B.")];
        snap_to_voice(&mut segs, &voice);
        assert!((segs[0].end - 3.0).abs() < 0.05, "fim {}", segs[0].end);
        assert!((segs[1].start - 3.5).abs() < 0.05, "início {}", segs[1].start);
    }

    #[test]
    fn o_inicio_nao_pega_o_fim_da_fala_do_personagem_anterior() {
        // Fala A até 3,0 s, pausa, fala B a partir de 3,5 s. A fala B está
        // marcada em 3,5 s; a anterior foi encurtada para 2,6 s.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 7];
        let mut seed = 11u32;
        for (i, v) in samples.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (1.0..3.0).contains(&t) || (3.5..6.0).contains(&t) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
            }
        }
        let voice = AudioBuffer::new(sr, samples);
        let mut segs = vec![Segment::new(0, 1.0, 2.6, "A."), Segment::new(1, 3.5, 6.0, "B.")];
        snap_to_voice(&mut segs, &voice);
        assert!((segs[1].start - 3.5).abs() < 0.05, "início {}", segs[1].start);
    }

    #[test]
    fn a_marca_adiantada_vai_para_onde_a_voz_comeca() {
        // O reconhecimento marcou 2,0–14,0 s, mas a voz só existe de 12,0 a 13,5 s.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 16];
        let mut seed = 3u32;
        for v in samples.iter_mut().take((sr as f64 * 13.5) as usize).skip(sr as usize * 12) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
        }
        let mut segs = vec![Segment::new(0, 2.0, 14.0, "I heard you")];
        snap_to_voice(&mut segs, &AudioBuffer::new(sr, samples));
        assert!((segs[0].start - 12.0).abs() < 0.06, "start {}", segs[0].start);
        assert!((segs[0].end - 13.5).abs() < 0.06, "end {}", segs[0].end);
    }

    #[test]
    fn pedaco_de_frase_sem_voz_na_janela_encosta_no_trecho_seguinte() {
        // "I heard you" marcado de 2,0 a 14,0 s sem voz nenhuma ali; a frase
        // continua em 14,0 s, onde a voz está.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 18];
        let mut seed = 5u32;
        for v in samples.iter_mut().take(sr as usize * 16).skip(sr as usize * 14) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
        }
        let voice = AudioBuffer::new(sr, samples);
        let mut segs = vec![Segment::new(0, 2.0, 14.0, "I heard you"), Segment::new(1, 14.0, 16.0, "guys talking last night.")];
        snap_to_voice(&mut segs, &voice);
        assert!((segs[0].start - 13.7).abs() < 1e-6, "start {}", segs[0].start);
        let joined = merge_fragments(segs, 8.0);
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].source_text, "I heard you guys talking last night.");
        // Frase fechada sem voz na janela não é mexida (pode ser fala baixa demais).
        let mut closed = vec![Segment::new(0, 2.0, 10.0, "Thanks."), Segment::new(1, 14.0, 16.0, "Next.")];
        snap_to_voice(&mut closed, &voice);
        assert_eq!(closed[0].start, 2.0);
    }

    #[test]
    fn fala_sem_voz_do_ator_e_descartada() {
        // Voz em 1–3 s, 5–6 s e 40–41 s; de 10 a 30 s só um estalo de 0,1 s.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 45];
        let mut seed = 7u32;
        for (i, v) in samples.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (1.0..3.0).contains(&t) || (5.0..6.0).contains(&t) || (40.0..41.0).contains(&t) || (20.0..20.1).contains(&t) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
            }
        }
        let voice = AudioBuffer::new(sr, samples);
        let lines = || {
            vec![
                Segment::new(0, 1.0, 3.0, "You're a dick, Thom."),
                Segment::new(1, 5.0, 6.0, "We're done."),
                Segment::new(2, 10.0, 30.0, "Thank you."),
                Segment::new(3, 40.0, 41.0, "I heard you."),
            ]
        };
        let mut s = lines();
        let gone = drop_silent_lines(&mut s, &voice);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].source_text, "Thank you.");
        assert!(s.iter().all(|x| x.source_text != "Thank you."));
        // Fala baixa (10 dB abaixo das outras) continua: é sussurro, não silêncio.
        let mut quiet = voice.clone();
        for v in &mut quiet.samples[5 * sr as usize..6 * sr as usize] {
            *v *= 0.3;
        }
        let mut s = lines();
        s.remove(2);
        assert!(drop_silent_lines(&mut s, &quiet).is_empty());
        // Fala curta quase sem voz fica: pode ser alguém falando baixo.
        let mut s = lines();
        s[2] = Segment::new(2, 10.0, 10.5, "you did?");
        assert!(drop_silent_lines(&mut s, &voice).is_empty());
        // Sem voz em lugar nenhum não há referência: nada sai.
        let mut s = lines();
        assert!(drop_silent_lines(&mut s, &AudioBuffer::new(sr, vec![0.0; sr as usize * 45])).is_empty());
    }

    #[test]
    fn cada_fala_segue_o_volume_do_ator() {
        // Ator: normal, grito (4x), sussurro (1/10), e uma fala sem voz
        // medida. A dublagem saiu com todas no mesmo volume.
        let levels = [
            (0.0, 1.0, 0.05, 0.02),
            (2.0, 3.0, 0.2, 0.02),
            (4.0, 5.0, 0.005, 0.02),
            (6.0, 7.0, 0.0001, 0.02),
            (8.0, 9.0, 0.05, 0.02),
        ];
        let g = actor_level_gains(&levels);
        assert!((g[0].2 - 1.0).abs() < 1e-6 && (g[4].2 - 1.0).abs() < 1e-6, "{g:?}");
        assert!((g[1].2 - 2.82).abs() < 1e-6, "grito limitado a +9 dB: {g:?}");
        assert!((g[2].2 - 0.5).abs() < 1e-6, "sussurro limitado a −6 dB: {g:?}");
        assert_eq!(g[3].2, 1.0, "sem voz do ator para medir: fica como está");
        assert!(actor_level_gains(&levels[..1]).is_empty());
        // O ganho entra com rampa e não vaza para fora da janela.
        let mut track = AudioBuffer::new(1000, vec![1.0; 3000]);
        apply_window_gains(&mut track, &[(1.0, 2.0, 2.0)]);
        assert_eq!((track.samples[999], track.samples[2000]), (1.0, 1.0));
        assert!((track.samples[1500] - 2.0).abs() < 1e-6 && track.samples[1001] < 1.2);
        // Duas falas sobrepostas, as duas a +9 dB: o trecho em comum fica em
        // +9 dB, não em +18.
        let mut track = AudioBuffer::new(1000, vec![1.0; 4000]);
        apply_window_gains(&mut track, &[(1.0, 2.5, 2.82), (2.0, 3.5, 2.82)]);
        let peak = track.samples.iter().fold(0.0f32, |m, v| m.max(*v));
        assert!((peak - 2.82).abs() < 1e-4, "{peak}");
        assert!((track.samples[2250] - 2.82).abs() < 1e-4);
        // Sobreposta com ganhos diferentes: vale o da fala que começa depois.
        let mut track = AudioBuffer::new(1000, vec![1.0; 4000]);
        apply_window_gains(&mut track, &[(2.0, 3.5, 0.5), (1.0, 2.5, 2.0)]);
        assert!((track.samples[1500] - 2.0).abs() < 1e-6 && (track.samples[2250] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_sintese_nunca_e_pedida_mais_devagar_que_o_normal() {
        let cfg = TimingConfig::default();
        assert_eq!(estimate_speed("a".repeat(60).as_str(), "b".repeat(30).as_str(), &cfg), 1.0);
        assert_eq!(estimate_speed("a".repeat(20).as_str(), "b".repeat(80).as_str(), &cfg), cfg.max_speed);
    }

    #[test]
    fn a_fronteira_entre_duas_falas_vai_para_a_pausa_da_voz() {
        // Voz de 1,0 a 3,0 s e de 4,5 a 6,0 s; o reconhecimento pôs a fronteira
        // em 5,2 s, 0,7 s depois de a segunda fala começar.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 8];
        let mut seed = 9u32;
        for (i, v) in samples.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (1.0..3.0).contains(&t) || (4.5..6.0).contains(&t) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
            }
        }
        let voice = AudioBuffer::new(sr, samples);
        let mut segs = vec![Segment::new(0, 1.0, 5.2, "I'm fine."), Segment::new(1, 5.2, 6.0, "I'm not.")];
        assert_eq!(align_boundaries_to_pauses(&mut segs, &voice), 1);
        assert!((segs[0].end - 3.0).abs() < 0.05, "fim {}", segs[0].end);
        assert!((segs[1].start - 4.5).abs() < 0.05, "início {}", segs[1].start);
        // Pausa curta (0,24 s) entre duas frases, com a marca 0,8 s atrasada:
        // vale quando a primeira fecha com ponto, não no meio de uma frase.
        let mut short = vec![0.0f32; sr as usize * 8];
        for (i, v) in short.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (1.0..1.8).contains(&t) || (2.04..6.0).contains(&t) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
            }
        }
        let short = AudioBuffer::new(sr, short);
        let mut two = vec![Segment::new(0, 1.0, 2.84, "I'm freaked out."), Segment::new(1, 2.84, 6.0, "I'm having nightmares.")];
        assert_eq!(align_boundaries_to_pauses(&mut two, &short), 1);
        assert!((two[0].end - 1.8).abs() < 0.05 && (two[1].start - 2.04).abs() < 0.05, "{} {}", two[0].end, two[1].start);
        let mut one = vec![Segment::new(0, 1.0, 2.84, "I'm having"), Segment::new(1, 2.84, 6.0, "nightmares.")];
        assert_eq!(align_boundaries_to_pauses(&mut one, &short), 0);
        // A mesma pausa curta, mas com ruído de fundo a 7% do pico: não é
        // silêncio de verdade, a marca do reconhecimento fica.
        let mut noisy = short.clone();
        for (i, v) in noisy.samples.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (1.8..2.04).contains(&t) {
                *v = if i % 2 == 0 { 0.012 } else { -0.012 };
            }
        }
        let mut two = vec![Segment::new(0, 1.0, 2.84, "I'm freaked out."), Segment::new(1, 2.84, 6.0, "I'm having nightmares.")];
        assert_eq!(align_boundaries_to_pauses(&mut two, &noisy), 0);
        // Silêncio no fim da segunda fala não é pausa entre as duas: a voz vai
        // de 2,04 a 6,0 s e a marca da segunda sobra até 6,5 s.
        let mut tail = vec![Segment::new(0, 4.6, 5.3, "We're done."), Segment::new(1, 5.4, 6.5, "We're done.")];
        assert_eq!(align_boundaries_to_pauses(&mut tail, &short), 0, "{} {}", tail[0].end, tail[1].start);
        // Fronteira que já está dentro da pausa: nada muda.
        let mut ok = vec![Segment::new(0, 1.0, 3.5, "a."), Segment::new(1, 3.6, 6.0, "b.")];
        assert_eq!(align_boundaries_to_pauses(&mut ok, &voice), 0);
        // Sem pausa por perto (fala emendada): a marca do reconhecimento fica.
        let mut glued = vec![Segment::new(0, 1.0, 2.0, "a"), Segment::new(1, 2.0, 3.0, "b.")];
        assert_eq!(align_boundaries_to_pauses(&mut glued, &voice), 0);
    }

    #[test]
    fn snap_moves_segment_to_voice_energy() {
        // Voz (ruído) só entre 1,0 s e 2,0 s; whisper marcou 0,5–2,8.
        let sr = 16_000u32;
        let mut samples = vec![0.0f32; sr as usize * 4];
        let mut seed = 7u32;
        for v in samples.iter_mut().take(sr as usize * 2).skip(sr as usize) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0) * 0.3;
        }
        let voice = AudioBuffer::new(sr, samples);
        let mut segs = vec![Segment::new(0, 0.5, 2.8, "hello world")];
        let moved = snap_to_voice(&mut segs, &voice);
        assert_eq!(moved, 1);
        assert!((segs[0].start - 1.0).abs() < 0.06, "start {}", segs[0].start);
        assert!((segs[0].end - 2.0).abs() < 0.06, "end {}", segs[0].end);
    }

    #[test]
    fn singing_detected_where_music_is_loud() {
        let sr = 16_000u32;
        let tone = |secs: f64, amp: f32| {
            AudioBuffer::new(sr, (0..(sr as f64 * secs) as usize).map(|i| ((i as f32) * 0.07).sin() * amp).collect())
        };
        // Voz constante; fundo: silêncio nos 2 primeiros segundos (fala a seco), depois alto.
        let voice = tone(8.0, 0.3);
        let mut bg = tone(8.0, 0.3);
        for v in bg.samples.iter_mut().take(sr as usize * 2) {
            *v = 0.0;
        }
        let mut segs = vec![
            Segment::new(0, 0.0, 2.0, "spoken intro"),
            Segment::new(1, 2.0, 5.0, "sung line"),
            Segment::new(2, 5.0, 8.0, "another sung line"),
        ];
        let n = classify_singing(&mut segs, &voice, &bg, ContentMode::Auto);
        assert_eq!(n, 2);
        assert_eq!(segs[0].kind, SegmentKind::Speech);
        assert!(segs[1].is_singing() && segs[2].is_singing());
        // Modo fala: nunca marca.
        let mut segs2 = segs.clone();
        assert_eq!(classify_singing(&mut segs2, &voice, &bg, ContentMode::Speech), 0);
        // Auto com pouco tempo musical: tratado como fala.
        let mut segs3 = vec![Segment::new(0, 0.0, 6.0, "long talk"), Segment::new(1, 6.0, 7.0, "jingle")];
        let mut bg3 = tone(8.0, 0.0);
        for v in bg3.samples.iter_mut().skip(sr as usize * 6) {
            *v = 0.3;
        }
        assert_eq!(classify_singing(&mut segs3, &voice, &bg3, ContentMode::Auto), 0);
        // Fundo alto o tempo todo, mas voz falada (tom sempre mudando): é jogo/filme, não música.
        let glide: Vec<f32> = {
            let mut phase = 0.0f32;
            (0..sr as usize * 8)
                .map(|i| {
                    let f = 120.0 + 80.0 * ((i as f32 / sr as f32) * 9.0).sin();
                    phase += 2.0 * std::f32::consts::PI * f / sr as f32;
                    phase.sin() * 0.3
                })
                .collect()
        };
        let spoken = AudioBuffer::new(sr, glide);
        let loud_bg = tone(8.0, 0.4);
        let mut segs4 = vec![Segment::new(0, 0.0, 4.0, "dialogue over score"), Segment::new(1, 4.0, 8.0, "more dialogue")];
        assert_eq!(classify_singing(&mut segs4, &spoken, &loud_bg, ContentMode::Auto), 0);
    }

    #[test]
    fn one_speaker_near_the_gender_cutoff_keeps_one_voice() {
        let mk =
            |n: usize| (0..n).map(|i| Segment::new(i, i as f64 * 2.0, i as f64 * 2.0 + 2.0, "line here")).collect::<Vec<_>>();
        // Um narrador oscilando em torno de 155 Hz: uma voz só.
        let mut segs = mk(8);
        let f0s: Vec<Option<f32>> = [122.0, 167.0, 137.0, 168.0, 167.0, 154.0, 171.0, 152.0].iter().map(|f| Some(*f)).collect();
        cluster_by_pitch(&mut segs, &f0s);
        assert!(segs.iter().all(|s| s.speaker == segs[0].speaker));
        // Homem e mulher de verdade: duas vozes.
        let mut segs = mk(8);
        let f0s: Vec<Option<f32>> = [115.0, 120.0, 210.0, 118.0, 220.0, 205.0, 122.0, 215.0].iter().map(|f| Some(*f)).collect();
        cluster_by_pitch(&mut segs, &f0s);
        assert_ne!(segs[0].speaker, segs[2].speaker);
        assert_eq!(segs[2].speaker, segs[4].speaker);
    }

    #[test]
    fn ghosts_are_filtered() {
        assert!(is_ghost(&Segment::new(0, 0.0, 2.0, "E-")));
        assert!(is_ghost(&Segment::new(0, 0.0, 0.1, "hello")));
        assert!(!is_ghost(&Segment::new(0, 0.0, 1.0, "hello")));
    }
    use crate::engines::*;

    struct Fake;
    impl Engine for Fake {
        fn info(&self) -> EngineInfo {
            EngineInfo { name: "fake".into(), model: "-".into(), device: "cpu".into() }
        }
    }
    impl Transcriber for Fake {
        fn transcribe(&self, _: &Path, _: Option<&Lang>) -> Result<Vec<Segment>> {
            Ok(vec![Segment::new(0, 0.5, 1.5, "Hello world."), Segment::new(1, 2.0, 3.0, "Second line.")])
        }
    }
    impl Translator for Fake {
        fn translate(&self, texts: &[&str], _: &Lang, _: &Lang) -> Result<Vec<String>> {
            Ok(texts.iter().map(|t| format!("PT: {t}")).collect())
        }
    }
    impl Synthesizer for Fake {
        fn synthesize(&self, text: &str, _: &Lang, _: Option<&Path>, _: f32) -> Result<AudioBuffer> {
            // 0.1s por palavra, tom constante
            let secs = 0.1 * text.split_whitespace().count() as f64 + 0.5;
            let n = (16000.0 * secs) as usize;
            Ok(AudioBuffer::new(16000, (0..n).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect()))
        }
    }

    /// Sintetizador de elenco para os testes de redublagem: uma voz por
    /// falante, trocável, e um contador de falas realmente sintetizadas.
    struct Cast {
        voices: std::sync::Mutex<std::collections::HashMap<String, String>>,
        revision: std::sync::atomic::AtomicUsize,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl Cast {
        fn new() -> Self {
            Self { voices: Default::default(), revision: Default::default(), calls: Default::default() }
        }
        fn voice(&self, seg: &Segment) -> String {
            let spk = seg.speaker.as_ref().map(|s| s.0.clone()).unwrap_or_default();
            self.voices.lock().unwrap().get(&spk).cloned().unwrap_or_else(|| "padrao".into())
        }
        fn take_calls(&self) -> usize {
            self.calls.swap(0, Ordering::Relaxed)
        }
    }
    impl Engine for Cast {
        fn info(&self) -> EngineInfo {
            EngineInfo { name: "cast".into(), model: "m".into(), device: "cpu".into() }
        }
    }
    impl Synthesizer for Cast {
        fn synthesize(&self, text: &str, _: &Lang, _: Option<&Path>, _: f32) -> Result<AudioBuffer> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let n = 1600 * (text.split_whitespace().count() + 3);
            Ok(AudioBuffer::new(16000, (0..n).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect()))
        }
        fn voice_for(&self, seg: &Segment) -> Option<String> {
            Some(self.voice(seg))
        }
        fn pin_voice(&self, speaker: &str, voice: &str) -> Result<()> {
            self.voices.lock().unwrap().insert(speaker.into(), voice.into());
            Ok(())
        }
        fn fingerprint(&self, seg: &Segment) -> Option<String> {
            Some(format!("cast|{}|rev{}", self.voice(seg), self.revision.load(Ordering::Relaxed)))
        }
    }

    #[test]
    fn o_timbre_decide_o_genero_e_o_tom_so_nos_extremos() {
        use crate::Gender::{Female, Male};
        // Homem exaltado: piso do tom em 157 Hz (feminino pelo tom), timbre masculino.
        assert_eq!(gender_from(157.0, Some(-0.02)), Male);
        assert_eq!(gender_from(157.0, None), Female);
        // Mulher de voz grave: timbre feminino vence o piso em 135 Hz.
        assert_eq!(gender_from(135.0, Some(0.09)), Female);
        // Extremos: o tom se impõe a uma leitura de timbre trocada.
        assert_eq!(gender_from(95.0, Some(0.03)), Male);
        assert_eq!(gender_from(260.0, Some(-0.03)), Female);
    }

    #[test]
    fn an_expressive_male_voice_is_not_taken_for_a_female_one() {
        let sr = 16_000u32;
        let tone = |f: f32, secs: f32| -> Vec<f32> {
            (0..(sr as f32 * secs) as usize)
                .map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / sr as f32).sin() * 0.5)
                .collect()
        };
        // Falante A: homem contando uma história — mediana em 175 Hz (acima do
        // corte de 165 Hz), mas a voz desce a 115 Hz em parte de cada fala.
        // Falante B: mulher — 220 Hz, descendo no máximo a 175 Hz.
        let mut samples = Vec::new();
        let mut segments = Vec::new();
        for i in 0..4 {
            let (who, high, low) = if i % 2 == 0 { ("A", 175.0, 115.0) } else { ("B", 220.0, 175.0) };
            let start = samples.len() as f64 / sr as f64;
            samples.extend(tone(high, 1.4));
            samples.extend(tone(low, 0.6));
            let mut s = Segment::new(i, start, samples.len() as f64 / sr as f64, "x");
            s.speaker = Some(Speaker(who.into()));
            segments.push(s);
        }
        estimate_genders(&mut segments, &AudioBuffer::new(sr, samples));
        // Pela mediana de cada fala, A cairia do lado feminino.
        assert!(segments[0].f0_hz.unwrap() > 165.0);
        assert_eq!(segments[0].gender, Some(crate::Gender::Male));
        assert_eq!(segments[2].gender, Some(crate::Gender::Male));
        assert_eq!(segments[1].gender, Some(crate::Gender::Female));
        assert_eq!(segments[3].gender, Some(crate::Gender::Female));
    }

    #[test]
    fn redub_regenerates_only_what_changed() {
        let dir = std::env::temp_dir().join(format!("dub-redub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("in.wav");
        AudioBuffer::silence(16000, 12.0).write_wav(&src).unwrap();
        let cast = Arc::new(Cast::new());
        let engines = EngineSet {
            transcriber: Arc::new(crate::engines::Unused("transcrição")),
            translator: Arc::new(crate::engines::Unused("tradução")),
            synthesizer: cast.clone(),
            separator: None,
            diarizer: None,
        };
        let cfg = PipelineConfig { sample_rate: 16000, ..Default::default() };
        let pipe = Pipeline::new(engines, cfg);
        let job =
            DubJob { audio: src.clone(), audio_hq: None, work_dir: dir.clone(), audio_cache: Some(dir.join("audio_cache")) };
        let line = |i: usize, who: &str, text: &str| {
            let mut s = Segment::new(i, 1.0 + 2.5 * i as f64, 3.0 + 2.5 * i as f64, "src");
            s.speaker = Some(Speaker(who.into()));
            s.target_text = Some(text.into());
            s
        };
        let base = vec![line(0, "A", "um"), line(1, "B", "dois"), line(2, "A", "três"), line(3, "B", "quatro")];
        let run = |segments: Vec<Segment>| {
            let prepared = Prepared {
                segments,
                voice_path: src.clone(),
                background_path: Some(src.clone()),
                separated: false,
                ducked: true,
                unrecognized: Vec::new(),
            };
            let out = pipe.finish(&job, prepared, None).unwrap();
            assert_eq!(out.synthesized, cast.take_calls(), "o contador do pipeline bate com a engine");
            (out.synthesized, out.reused)
        };

        // Primeira dublagem: tudo é gerado (e nada é traduzido: já veio com texto).
        assert_eq!(run(base.clone()), (4, 0));
        // Reprocessar sem alterações: nenhum áudio regenerado.
        assert_eq!(run(base.clone()), (0, 4));
        // Alterar a tradução de uma fala: só ela.
        let mut edited = base.clone();
        edited[2].target_text = Some("três, revisado".into());
        assert_eq!(run(edited.clone()), (1, 3));
        // Trocar a voz de um personagem: só as falas dele.
        cast.pin_voice("B", "outra").unwrap();
        assert_eq!(run(edited.clone()), (2, 2));
        // Corrigir o personagem de uma fala: só aquela fala.
        edited[0].speaker = Some(Speaker("B".into()));
        assert_eq!(run(edited.clone()), (1, 3));
        // Voltar a voz antiga reaproveita o que já tinha sido gerado com ela.
        cast.pin_voice("B", "padrao").unwrap();
        assert_eq!(run(edited.clone()), (0, 4));
        // Atualizar o motor ou o modelo de voz invalida os áudios dependentes.
        cast.revision.store(1, Ordering::Relaxed);
        assert_eq!(run(edited), (4, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn end_to_end_with_fakes() {
        let dir = std::env::temp_dir().join(format!("dub-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("in.wav");
        AudioBuffer::silence(16000, 4.0).write_wav(&src).unwrap();

        let f = Arc::new(Fake);
        let engines =
            EngineSet { transcriber: f.clone(), translator: f.clone(), synthesizer: f.clone(), separator: None, diarizer: None };
        let cfg = PipelineConfig { sample_rate: 16000, ..Default::default() };
        let (tx, rx) = crossbeam_channel::unbounded();
        let out = Pipeline::new(engines, cfg)
            .run(&DubJob { audio: src, audio_hq: None, work_dir: dir.clone(), audio_cache: None }, Some(tx))
            .unwrap();

        assert_eq!(out.segments.len(), 2);
        assert_eq!(out.segments[0].target_text.as_deref(), Some("PT: Hello world."));
        assert!(out.mixed_wav.exists() && out.srt.exists());
        let mixed = AudioBuffer::read_wav(&out.mixed_wav).unwrap();
        assert!(mixed.duration() >= 3.0);
        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|e| e.stage == Stage::Done));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Separador falso: a "voz" é o próprio áudio de entrada e o "fundo" é um
    /// tom alto só depois de 2 s — ou seja, fala a seco e depois música.
    struct FakeSep;
    impl Engine for FakeSep {
        fn info(&self) -> EngineInfo {
            EngineInfo { name: "fake-sep".into(), model: "-".into(), device: "cpu".into() }
        }
    }
    impl Separator for FakeSep {
        fn separate(&self, audio: &Path, out_dir: &Path) -> Result<(PathBuf, PathBuf)> {
            let src = AudioBuffer::read_wav(audio)?;
            let sr = src.sample_rate;
            let voice = out_dir.join("voice.wav");
            let bg = out_dir.join("bg.wav");
            src.write_wav(&voice)?;
            let mut b = AudioBuffer::silence(sr, src.duration());
            for (i, v) in b.samples.iter_mut().enumerate().skip(sr as usize * 2) {
                *v = ((i as f32) * 0.09).sin() * 0.5;
            }
            b.write_wav(&bg)?;
            Ok((voice, bg))
        }
    }
    struct FakeSung;
    impl Engine for FakeSung {
        fn info(&self) -> EngineInfo {
            Fake.info()
        }
    }
    impl Transcriber for FakeSung {
        fn transcribe(&self, _: &Path, _: Option<&Lang>) -> Result<Vec<Segment>> {
            // 0–2 s fala a seco; 2–8 s canto (fundo alto) num bloco longo sem pontuação.
            Ok(vec![
                Segment::new(0, 0.2, 1.8, "spoken intro words"),
                Segment::new(1, 2.0, 8.0, "sung words keep going and going without any punctuation at all here"),
            ])
        }
    }

    /// Separador falso com música alta o tempo todo.
    struct LoudSep;
    impl Engine for LoudSep {
        fn info(&self) -> EngineInfo {
            EngineInfo { name: "loud-sep".into(), model: "-".into(), device: "cpu".into() }
        }
    }
    impl Separator for LoudSep {
        fn separate(&self, audio: &Path, out_dir: &Path) -> Result<(PathBuf, PathBuf)> {
            let src = AudioBuffer::read_wav(audio)?;
            let sr = src.sample_rate;
            let voice = out_dir.join("voice.wav");
            let bg = out_dir.join("bg.wav");
            src.write_wav(&voice)?;
            let n = src.samples.len();
            AudioBuffer::new(sr, (0..n).map(|i| ((i as f32) * 0.011).sin() * 0.6).collect()).write_wav(&bg)?;
            Ok((voice, bg))
        }
    }

    #[test]
    fn dubbed_voice_sits_above_loud_music() {
        let dir = std::env::temp_dir().join(format!("dub-level-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("in.wav");
        let sr = 16000u32;
        AudioBuffer::new(sr, (0..sr as usize * 4).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect()).write_wav(&src).unwrap();
        let f = Arc::new(Fake);
        let engines = EngineSet {
            transcriber: f.clone(),
            translator: f.clone(),
            synthesizer: f.clone(),
            separator: Some(Arc::new(LoudSep)),
            diarizer: None,
        };
        let cfg = PipelineConfig {
            sample_rate: sr,
            align_to_voice: false,
            content: ContentMode::Speech,
            match_loudness: false,
            ..Default::default()
        };
        let out = Pipeline::new(engines, cfg)
            .run(&DubJob { audio: src, audio_hq: None, work_dir: dir.clone(), audio_cache: None }, None)
            .unwrap();
        // Mede no próprio resultado: voz (trilha dublada escalada) vs fundo.
        let (_, chans) = AudioBuffer::read_wav_channels(&out.mixed_wav).unwrap();
        let mixed = AudioBuffer::new(sr, chans[0].clone());
        let win = [(out.segments[0].start + 0.1, out.segments[0].start + 0.6)];
        let total = mixed.rms_in_windows(&win);
        // Fundo nesse trecho: 0,6 de seno, abaixado pelo ducking (0,5) e pelo ganho (0,9).
        let bg = 0.6 * 0.707 * 0.5 * 0.9;
        let voice = (total * total - bg * bg).max(0.0).sqrt();
        let diff = db(voice) - db(bg);
        assert!(diff > 4.0, "voz deveria ficar ~6 dB acima do fundo, ficou {diff:.1} dB");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn music_mode_keeps_original_voice_and_skips_tts() {
        let dir = std::env::temp_dir().join(format!("dub-music-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("in.wav");
        let sr = 16000u32;
        // Voz original: tom constante de 0,3 ao longo de 8 s.
        AudioBuffer::new(sr, (0..sr as usize * 8).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect()).write_wav(&src).unwrap();

        let run = |match_loudness: bool| {
            let f = Arc::new(Fake);
            let engines = EngineSet {
                transcriber: Arc::new(FakeSung),
                translator: f.clone(),
                synthesizer: f.clone(),
                separator: Some(Arc::new(FakeSep)),
                diarizer: None,
            };
            let cfg = PipelineConfig {
                sample_rate: sr,
                align_to_voice: false,
                max_segment_secs: 3.0,
                match_loudness,
                content: ContentMode::Auto,
                ..Default::default()
            };
            Pipeline::new(engines, cfg)
                .run(&DubJob { audio: src.clone(), audio_hq: None, work_dir: dir.clone(), audio_cache: None }, None)
                .unwrap()
        };
        let out = run(false);

        // O bloco de 6 s foi quebrado e tudo depois de 2 s virou canto.
        assert!(out.segments.len() >= 3, "{:?}", out.segments.len());
        assert!(!out.segments[0].is_singing());
        assert!(out.segments[0].dubbed_wav.is_some());
        assert!(out.segments[1..].iter().all(|s| s.is_singing() && s.dubbed_wav.is_none()));
        // Tradução existe para a legenda mesmo nos cantados.
        assert!(out.segments.iter().all(|s| s.target_text.is_some()));
        // Na mix, os trechos cantados têm a voz original somada ao fundo.
        let (_, chans) = AudioBuffer::read_wav_channels(&out.mixed_wav).unwrap();
        let mixed = AudioBuffer::new(sr, chans[0].clone());
        let sung = mixed.slice_seconds(4.0, 7.0).rms();
        let bg_only = 0.9 * AudioBuffer::new(sr, (0..sr as usize * 3).map(|i| ((i as f32) * 0.09).sin() * 0.5).collect()).rms();
        assert!(sung > bg_only * 1.1, "canto {sung} vs fundo {bg_only}");

        // Com o volume casado, a mix fica no nível do original (0,3/√2 ≈ 0,21).
        let out = run(true);
        let (_, chans) = AudioBuffer::read_wav_channels(&out.mixed_wav).unwrap();
        let whole = AudioBuffer::new(sr, chans[0].clone()).rms();
        assert!((whole - 0.212).abs() < 0.04, "rms {whole}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn srt_format() {
        let s = to_srt(&[Segment::new(0, 1.5, 2.25, "x")]);
        assert!(s.starts_with("1\n00:00:01,500 --> 00:00:02,250\nx\n"));
    }
}
