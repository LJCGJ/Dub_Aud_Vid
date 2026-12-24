//! Execução de uma dublagem de vídeo ponta a ponta, com eventos para a UI.

use crate::engines::{self, EngineChoice};
use crate::project::{self, Project, ProjectMeta};
use anyhow::{Context, Result};
use dub_core::engines::EngineInfo;
use dub_core::{Backend, DubJob, Lang, Pipeline, PipelineConfig, Progress, Segment};
use dub_input_video::{VideoInput, VideoOptions};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Tudo que um job precisa. Serializável para a UI mandar como JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRequest {
    /// Caminho local ou URL.
    pub source: String,
    /// Arquivo de saída completo. Tem prioridade sobre `output_dir`.
    pub output: Option<PathBuf>,
    /// Pasta de saída; o nome vira `<título>.dub.<idioma>.mp4`. `None` = ao lado
    /// do original (ou pasta atual, para URL).
    pub output_dir: Option<PathBuf>,
    /// Pasta de trabalho; `None` = `dub_work/<título>`.
    pub work_dir: Option<PathBuf>,
    pub source_lang: Option<String>,
    pub target_lang: String,
    pub force_cpu: bool,
    /// Política de uso do hardware (eco | balanced | max).
    pub performance: dub_core::Performance,
    /// Como repartir CPU/GPU (auto | cpu | gpu | split).
    #[serde(default)]
    pub device_mode: dub_core::DeviceMode,
    pub engines: EngineChoice,
    pub keep_original_audio: bool,
    pub embed_subtitles: bool,
    pub background_gain: f32,
    pub max_speed: f32,
    pub ffmpeg_stretch: bool,
    /// Fala, música ou decidir por trecho (auto). Em música, o canto original
    /// fica e só a fala é dublada; a tradução vai para a legenda.
    #[serde(default)]
    pub content: dub_core::ContentMode,
    /// Legenda local (SRT/VTT) no idioma original, no lugar da transcrição.
    #[serde(default)]
    pub subtitles: Option<PathBuf>,
    /// Para URLs do YouTube, tentar a legenda do próprio vídeo antes do whisper.
    #[serde(default = "default_true")]
    pub online_subtitles: bool,
    /// Ler a legenda que o vídeo mostra na tela (comum em gameplay) e usar o
    /// texto e os nomes dela no lugar do que a transcrição ouviu.
    #[serde(default = "default_true")]
    pub screen_text: bool,
}

fn default_true() -> bool {
    true
}

impl Default for JobRequest {
    fn default() -> Self {
        Self {
            source: String::new(),
            output: None,
            output_dir: None,
            work_dir: None,
            source_lang: Some("en".into()),
            target_lang: "pt-BR".into(),
            force_cpu: false,
            performance: dub_core::Performance::default(),
            device_mode: dub_core::DeviceMode::default(),
            engines: EngineChoice::default(),
            keep_original_audio: true,
            embed_subtitles: true,
            background_gain: 0.9,
            max_speed: 1.35,
            ffmpeg_stretch: false,
            content: dub_core::ContentMode::Speech,
            subtitles: None,
            online_subtitles: true,
            screen_text: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineLine {
    pub role: String,
    pub name: String,
    pub model: String,
    pub device: String,
    pub native: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub video: PathBuf,
    pub srt: PathBuf,
    /// Legenda com o texto reconhecido no idioma original.
    #[serde(default)]
    pub srt_source: PathBuf,
    pub work_dir: PathBuf,
    pub title: String,
    pub segments: Vec<Segment>,
    pub elapsed_secs: u64,
    /// Segmentos acelerados acima de 1.25x (tradução longa demais para a janela).
    pub rushed_segments: usize,
    /// Trechos tratados como canto (voz original mantida, tradução só na legenda).
    #[serde(default)]
    pub sung_segments: usize,
    /// De onde veio o texto original: "legenda" (arquivo/YouTube) ou "áudio" (whisper).
    #[serde(default)]
    pub transcript_source: String,
    /// Falas cujo áudio foi gerado nesta execução e falas reaproveitadas do
    /// cache do projeto (nada mudou nelas).
    #[serde(default)]
    pub synthesized_segments: usize,
    #[serde(default)]
    pub reused_segments: usize,
    /// Trechos (início, fim) com voz e quase nenhum texto reconhecido.
    #[serde(default)]
    pub unrecognized_speech: Vec<(f64, f64)>,
}

/// Eventos emitidos durante o job, na ordem em que acontecem.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobEvent {
    /// Mensagem de status livre ("baixando vídeo", "carregando engines"...).
    Status {
        message: String,
    },
    /// Dispositivo escolhido.
    Device {
        device: String,
        gpu_name: Option<String>,
        /// Modo escolhido (auto | cpu | gpu | split).
        mode: String,
        /// Onde cada etapa vai rodar e por quê.
        plan: Vec<dub_core::DevicePlan>,
        ram_free_mb: Option<u64>,
    },
    /// Vídeo aberto.
    Opened {
        title: String,
        work_dir: PathBuf,
    },
    /// Engines carregadas.
    Engines {
        engines: Vec<EngineLine>,
    },
    /// Progresso de uma etapa do pipeline.
    Progress(Progress),
    Done(JobResult),
    Error {
        message: String,
    },
}

/// Executa o job inteiro na thread atual. `on_event` recebe cada evento; `cancel`
/// pode ser setado de outra thread para interromper no próximo ponto seguro.
pub fn run_video_job(req: &JobRequest, cancel: Arc<AtomicBool>, mut on_event: impl FnMut(JobEvent)) -> Result<JobResult> {
    let started = Instant::now();
    let mode = if req.force_cpu { dub_core::DeviceMode::Cpu } else { req.device_mode };
    let backend = Backend::detect()
        .with_performance(req.performance)
        .with_mode(mode)
        .with_compiled_gpu(crate::doctor::whisper_gpu_compiled(), crate::doctor::tts_gpu_compiled());
    lower_process_priority();
    on_event(JobEvent::Device {
        device: backend.preferred.to_string(),
        gpu_name: backend.gpu_name.clone(),
        mode: backend.mode.to_string(),
        plan: backend.plan(),
        ram_free_mb: backend.ram_free_mb,
    });

    // 1. Entrada ----------------------------------------------------------
    on_event(JobEvent::Status {
        message: if dub_media::YtDlp::is_url(&req.source) { "baixando vídeo".into() } else { "abrindo vídeo".into() },
    });
    let tmp_work = req.work_dir.clone().unwrap_or_else(|| PathBuf::from("dub_work").join("_tmp"));
    let sub_lang = if req.online_subtitles && req.subtitles.is_none() {
        Some(req.source_lang.as_deref().filter(|s| !s.is_empty()).unwrap_or("en").to_string())
    } else {
        None
    };
    let input = VideoInput::open_with_subtitles(&req.source, &tmp_work, sub_lang.as_deref()).context("abrir vídeo")?;
    let work_dir = req.work_dir.clone().unwrap_or_else(|| PathBuf::from("dub_work").join(sanitize(&input.title)));
    let mut input = input.with_work_dir(&work_dir)?;
    if let Some(subs) = &req.subtitles {
        input = input.with_subtitles(subs).context("legenda informada")?;
    }
    if let Some(subs) = &input.subtitles {
        on_event(JobEvent::Status { message: format!("usando legenda: {}", subs.display()) });
    }
    let _lock = project::ProjectLock::acquire(&work_dir)?;
    on_event(JobEvent::Opened { title: input.title.clone(), work_dir: work_dir.clone() });
    check_cancel(&cancel)?;

    on_event(JobEvent::Status { message: "extraindo áudio".into() });
    let job = input.prepare().context("extrair áudio")?;
    check_cancel(&cancel)?;

    // 2. Engines ----------------------------------------------------------
    on_event(JobEvent::Status { message: "carregando engines".into() });
    let mut built = engines::build(&req.engines, &backend, &work_dir)?;
    if let Some(subs) = &input.subtitles {
        // Legenda pronta no lugar do whisper: mesmo contrato, texto muito melhor
        // em música e em vídeos com legenda oficial.
        built.engines.transcriber = Arc::new(dub_core::SubtitleTranscriber::new(subs));
        built.native_roles.retain(|r| *r != "transcriber");
    }
    let lines = built
        .engines
        .describe()
        .into_iter()
        .map(|(role, info): (&str, EngineInfo)| EngineLine {
            role: role.to_string(),
            name: info.name,
            model: info.model,
            device: info.device,
            native: built.native_roles.contains(&role),
        })
        .collect();
    on_event(JobEvent::Engines { engines: lines });
    check_cancel(&cancel)?;

    // 3. Pipeline ---------------------------------------------------------
    let mut cfg = pipeline_config(req);
    // Com legenda pronta (arquivo ou YouTube) não há o que conferir na tela.
    if req.screen_text && input.subtitles.is_none() {
        cfg.screen_lines = screen_lines(&input.video, &work_dir, &mut on_event);
        check_cancel(&cancel)?;
    }
    let stretcher = engines::default_stretcher(req.ffmpeg_stretch)?;
    let built_synth = built.engines.synthesizer.clone();
    let pipeline = Pipeline::new(built.engines, cfg).with_stretcher(stretcher);

    let voice_of = built_synth.clone();
    let output = pump(&pipeline, &cancel, &mut on_event, |tx| pipeline.run(&job, tx)).context("pipeline de dublagem")?;

    // 4. Saída ------------------------------------------------------------
    on_event(JobEvent::Status { message: "gerando vídeo final".into() });
    let default_out = input.default_output(&req.target_lang);
    let mut out_path = match (&req.output, &req.output_dir) {
        (Some(o), _) => o.clone(),
        (None, Some(dir)) => dir.join(default_out.file_name().unwrap_or_default()),
        (None, None) => default_out,
    };
    // "Teste" vira "Teste.mp4": o ffmpeg escolhe o formato pela extensão e sem
    // ela falha no último passo, depois de todo o trabalho feito.
    if out_path.extension().is_none() {
        out_path.set_extension("mp4");
    }
    if out_path.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            out_path = cwd.join(out_path);
        }
    }
    let opts =
        VideoOptions { keep_original_audio: req.keep_original_audio, embed_subtitles: req.embed_subtitles, ..Default::default() };
    // 4b. Projeto --------------------------------------------------------
    // Guarda personagens, falas e trilhas para revisar e redublar depois sem
    // refazer a separação, a transcrição e a identificação de falantes. Vai
    // antes da montagem do arquivo final: se ela falhar, o trabalho feito
    // até aqui não se perde e `dub project redub` termina de onde parou.
    let transcript_source: String = if input.subtitles.is_some() { "legenda".into() } else { "áudio".into() };
    let meta = ProjectMeta {
        format: project::FORMAT_VERSION,
        dub_version: env!("CARGO_PKG_VERSION").into(),
        title: input.title.clone(),
        request: req.clone(),
        video: project::portable(&work_dir, &input.video),
        audio: project::portable(&work_dir, &job.audio),
        audio_hq: job.audio_hq.as_deref().map(|p| project::portable(&work_dir, p)),
        voice_path: PathBuf::new(),
        background_path: None,
        separated: false,
        ducked: true,
        output: Some(out_path.clone()),
        transcript_source: transcript_source.clone(),
        unrecognized: output.unrecognized.clone(),
        pending_changes: false,
    };
    let saved = save_project(&work_dir, meta, &output, built_synth_info(&voice_of), |s| voice_of.voice_for(s), &mut on_event);
    match &saved {
        Ok(()) => on_event(JobEvent::Status { message: format!("projeto salvo em {}", work_dir.display()) }),
        // Falhar em guardar o projeto não impede a dublagem de sair.
        Err(e) => on_event(JobEvent::Status { message: format!("aviso: projeto não foi salvo ({e:#})") }),
    }

    let final_path = input.finish(&output, &out_path, &opts).context("remux")?;
    // O nome final pode diferir do pedido (origem só de áudio sai como áudio).
    if saved.is_ok() && final_path != out_path {
        if let Ok(mut p) = Project::load(&work_dir) {
            p.meta.output = Some(final_path.clone());
            let _ = p.save();
        }
    }

    let result = JobResult {
        video: final_path,
        srt: output.srt.clone(),
        srt_source: output.srt_source.clone(),
        work_dir,
        title: input.title.clone(),
        rushed_segments: output.segments.iter().filter(|s| s.speed_factor > 1.25).count(),
        sung_segments: output.segments.iter().filter(|s| s.is_singing()).count(),
        transcript_source,
        synthesized_segments: output.synthesized,
        reused_segments: output.reused,
        unrecognized_speech: output.unrecognized.clone(),
        segments: output.segments,
        elapsed_secs: started.elapsed().as_secs(),
    };
    on_event(JobEvent::Done(result.clone()));
    Ok(result)
}

/// Abaixo disto não é legenda: é um letreiro ou um aviso solto na imagem.
const MIN_SCREEN_LINES: usize = 5;

/// Lê a legenda da tela, se o leitor estiver instalado e o vídeo tiver uma.
/// Qualquer falha aqui só tira a ajuda da legenda: a dublagem segue.
#[cfg(feature = "native")]
fn screen_lines(video: &Path, work_dir: &Path, on_event: &mut impl FnMut(JobEvent)) -> Vec<dub_core::screen_subs::ScreenLine> {
    use crate::screen_subs;
    if !screen_subs::model_available() {
        return Vec::new();
    }
    on_event(JobEvent::Status { message: "procurando legenda na tela".into() });
    let read = dub_media::Ffmpeg::locate()
        .map_err(anyhow::Error::from)
        .and_then(|ff| screen_subs::read(&ff, video, screen_subs::Options::default(), |_| {}).map_err(anyhow::Error::from));
    match read {
        Ok((lines, _)) if lines.len() >= MIN_SCREEN_LINES => {
            if let Ok(json) = serde_json::to_string_pretty(&lines) {
                let _ = std::fs::write(work_dir.join("screen_lines.json"), json);
            }
            on_event(JobEvent::Status { message: format!("legenda na tela: {} falas lidas", lines.len()) });
            lines
        }
        Ok(_) => {
            on_event(JobEvent::Status { message: "sem legenda na tela".into() });
            Vec::new()
        }
        Err(e) => {
            tracing::warn!("não foi possível ler a legenda da tela: {e:#}");
            Vec::new()
        }
    }
}

#[cfg(not(feature = "native"))]
fn screen_lines(_: &Path, _: &Path, _: &mut impl FnMut(JobEvent)) -> Vec<dub_core::screen_subs::ScreenLine> {
    Vec::new()
}

fn pipeline_config(req: &JobRequest) -> PipelineConfig {
    PipelineConfig {
        source_lang: req.source_lang.as_deref().filter(|s| !s.is_empty()).map(Lang::from),
        target_lang: Lang::from(req.target_lang.as_str()),
        background_gain: req.background_gain,
        content: req.content,
        timing: dub_core::timing::TimingConfig { max_speed: req.max_speed, ..Default::default() },
        ..Default::default()
    }
}

/// Roda o pipeline numa thread, repassando o progresso como eventos e o
/// cancelamento externo para o pipeline.
fn pump<F>(
    pipeline: &Pipeline,
    cancel: &Arc<AtomicBool>,
    on_event: &mut impl FnMut(JobEvent),
    work: F,
) -> dub_core::Result<dub_core::pipeline::DubOutput>
where
    F: FnOnce(Option<crossbeam_channel::Sender<Progress>>) -> dub_core::Result<dub_core::pipeline::DubOutput> + Send,
{
    let pipe_cancel = pipeline.cancel_handle();
    let ext_cancel = cancel.clone();
    let watcher_stop = Arc::new(AtomicBool::new(false));
    let watcher_stop2 = watcher_stop.clone();
    let watcher = std::thread::spawn(move || {
        while !watcher_stop2.load(Ordering::Relaxed) {
            if ext_cancel.load(Ordering::Relaxed) {
                pipe_cancel.store(true, Ordering::Relaxed);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });

    let (tx, rx) = crossbeam_channel::unbounded::<Progress>();
    let run = std::thread::scope(|s| {
        let h = s.spawn(move || work(Some(tx)));
        // Não espera o canal fechar: uma engine pode guardar um clone do sender
        // para sempre (o whisper-rs nunca libera o callback de progresso), e aí
        // `rx.iter()` nunca terminaria. Termina quando a thread do pipeline
        // terminar, drenando o que sobrou.
        loop {
            match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(p) => on_event(JobEvent::Progress(p)),
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    if h.is_finished() {
                        while let Ok(p) = rx.try_recv() {
                            on_event(JobEvent::Progress(p));
                        }
                        break;
                    }
                }
            }
        }
        h.join().expect("pipeline thread")
    });
    watcher_stop.store(true, Ordering::Relaxed);
    let _ = watcher.join();
    run
}

/// Voz de uma engine que não escolhe por falante: o modelo carregado.
fn built_synth_info(synth: &Arc<dyn dub_core::Synthesizer>) -> String {
    synth.info().model
}

fn save_project(
    work_dir: &std::path::Path,
    mut meta: ProjectMeta,
    output: &dub_core::pipeline::DubOutput,
    single_voice: String,
    voice_of: impl Fn(&Segment) -> Option<String>,
    on_event: &mut impl FnMut(JobEvent),
) -> Result<()> {
    meta.separated = output.separated;
    meta.ducked = output.ducked;
    meta.voice_path = project::portable(work_dir, &output.voice_path);
    meta.background_path = output.background_wav.as_deref().map(|p| project::portable(work_dir, p));
    let mut p =
        Project::from_run(work_dir, meta, &output.project_segments, |s| voice_of(s).or_else(|| Some(single_voice.clone())));
    p.record_placement(&output.dub_ends);
    // A nova identificação de falantes não conserva a identidade dos personagens.
    // Guarda a revisão anterior, inclusive quando os JSON foram editados à mão.
    if Project::exists(work_dir) {
        let backup = backup_project(work_dir)?;
        on_event(JobEvent::Status { message: format!("projeto anterior guardado em {}", backup.display()) });
    }
    publish_voice_track(work_dir, output)?;
    p.save()?;
    crate::storage::remember(work_dir);
    Ok(())
}

/// A trilha da voz dublada sai da mixagem com nome provisório e só toma o
/// lugar da anterior aqui, junto com o cadastro: assim a nota de semelhança
/// nunca mede uma trilha que o projeto não descreve.
fn publish_voice_track(work_dir: &std::path::Path, output: &dub_core::pipeline::DubOutput) -> Result<()> {
    let published = work_dir.join(dub_core::pipeline::VOICE_TRACK);
    if output.voice_wav.is_file() && output.voice_wav != published {
        std::fs::rename(&output.voice_wav, &published).with_context(|| format!("gravar {}", published.display()))?;
    }
    Ok(())
}

fn backup_project(work_dir: &std::path::Path) -> Result<PathBuf> {
    let root = work_dir.join("backup");
    std::fs::create_dir_all(&root).with_context(|| format!("criar {}", root.display()))?;
    let mut timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let backup = loop {
        let dir = root.join(timestamp.to_string());
        match std::fs::create_dir(&dir) {
            Ok(()) => break dir,
            // Duas dublagens no mesmo segundo também precisam de cópias distintas.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => timestamp += 1,
            Err(e) => return Err(e).with_context(|| format!("criar {}", dir.display())),
        }
    };
    for name in [project::PROJECT_FILE, project::CHARACTERS_FILE, project::SEGMENTS_FILE] {
        std::fs::copy(work_dir.join(name), backup.join(name))
            .with_context(|| format!("guardar {name} em {}", backup.display()))?;
    }
    Ok(backup)
}

/// Opções de uma redublagem.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RedubRequest {
    /// Pasta do projeto.
    pub project: PathBuf,
    /// Arquivo de saída; `None` = o mesmo da última dublagem.
    pub output: Option<PathBuf>,
    pub force_cpu: bool,
}

/// Vozes instaladas que um personagem pode receber.
pub fn installed_voices() -> Vec<String> {
    let mut v: Vec<String> = crate::voices::list()
        .into_iter()
        .filter(|v| v.installed && v.name != crate::voices::AUTO_VOICE)
        .map(|v| v.name)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Redubla um projeto: aplica o cadastro de personagens e gera de novo só o
/// áudio das falas cuja assinatura mudou (texto, personagem, voz ou modelo).
/// Não separa, não transcreve, não identifica falantes e não traduz.
pub fn run_redub(req: &RedubRequest, cancel: Arc<AtomicBool>, on_event: impl FnMut(JobEvent)) -> Result<JobResult> {
    redub_with_change(req, None, cancel, on_event)
}

pub fn redub_with_change(
    req: &RedubRequest,
    change: Option<&crate::tuning::Change>,
    cancel: Arc<AtomicBool>,
    mut on_event: impl FnMut(JobEvent),
) -> Result<JobResult> {
    let started = Instant::now();
    let _lock = project::ProjectLock::acquire(&req.project)?;
    let mut project = Project::load(&req.project)?;
    let adjusted = change.map(|c| crate::tuning::apply(&mut project, c)).transpose()?;
    let orig = project.meta.request.clone();
    let mode = if req.force_cpu || orig.force_cpu { dub_core::DeviceMode::Cpu } else { orig.device_mode };
    let backend = Backend::detect()
        .with_performance(orig.performance)
        .with_mode(mode)
        .with_compiled_gpu(crate::doctor::whisper_gpu_compiled(), crate::doctor::tts_gpu_compiled());
    lower_process_priority();
    on_event(JobEvent::Opened { title: project.meta.title.clone(), work_dir: project.dir.clone() });
    // Um projeto limpo guarda os áudios compactados: voltam antes de usar.
    crate::storage::ready(&project.dir)?;
    // Sem a voz do ator ou o áudio em alta a redublagem ainda rodaria, com
    // outro volume e sem avisar: para aqui e diz o que falta.
    let missing = crate::storage::missing(&project);
    if !missing.is_empty() {
        let names: Vec<String> = missing.iter().map(|f| f.display().to_string()).collect();
        anyhow::bail!(
            "faltam arquivos do projeto, movidos ou apagados: {}. Sem eles não dá para redublar; duble o vídeo de novo.",
            names.join(", ")
        );
    }

    // Só a síntese, com todas as vozes instaladas como elenco: é o cadastro
    // de personagens que diz quem fala com qual.
    on_event(JobEvent::Status { message: "carregando vozes".into() });
    let choice = EngineChoice { synth_only: true, voice: Some(crate::voices::AUTO_VOICE.into()), ..orig.engines.clone() };
    let built = engines::build_with_project_voices(&choice, &backend, &project.dir, &project.characters)?;
    let synth = built.engines.synthesizer.clone();
    check_cancel(&cancel)?;

    let job = DubJob {
        audio: project.audio(),
        audio_hq: project.audio_hq(),
        work_dir: project.dir.clone(),
        audio_cache: Some(project.audio_cache()),
    };
    let stretcher = engines::default_stretcher(orig.ffmpeg_stretch)?;
    let pipeline = Pipeline::new(built.engines, pipeline_config(&orig)).with_stretcher(stretcher);
    let prepared = project.prepared();
    let output = pump(&pipeline, &cancel, &mut on_event, |tx| pipeline.finish(&job, prepared, tx)).context("redublagem")?;

    on_event(JobEvent::Status { message: "gerando vídeo final".into() });
    let video = project.video();
    let input = VideoInput::open(&video.to_string_lossy(), &project.dir).context("abrir vídeo do projeto")?;
    let mut out_path = adjusted
        .or_else(|| req.output.clone())
        .or_else(|| project.meta.output.clone())
        .unwrap_or_else(|| input.default_output(&orig.target_lang));
    if out_path.extension().is_none() {
        out_path.set_extension("mp4");
    }
    if out_path.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            out_path = cwd.join(out_path);
        }
    }
    let opts = VideoOptions {
        keep_original_audio: orig.keep_original_audio,
        embed_subtitles: orig.embed_subtitles,
        ..Default::default()
    };
    let final_path = input.finish(&output, &out_path, &opts).context("remux")?;

    // Personagens que a dublagem escolheu a voz passam a tê-la registrada.
    for c in &mut project.characters {
        if c.voice_id.is_none() {
            let mut probe = Segment::new(0, 0.0, 0.0, "");
            probe.speaker = Some(dub_core::Speaker(c.character_id.clone()));
            probe.gender = c.gender;
            probe.f0_hz = c.f0_hz;
            c.voice_id = synth.voice_for(&probe);
        }
    }
    project.record_audio(&output.project_segments);
    project.record_placement(&output.dub_ends);
    project.meta.output = Some(final_path.clone());
    project.meta.pending_changes = false;
    publish_voice_track(&project.dir, &output)?;
    project.save()?;
    crate::storage::remember(&project.dir);

    let result = JobResult {
        video: final_path,
        srt: output.srt.clone(),
        srt_source: output.srt_source.clone(),
        work_dir: project.dir.clone(),
        title: project.meta.title.clone(),
        rushed_segments: output.segments.iter().filter(|s| s.speed_factor > 1.25).count(),
        sung_segments: output.segments.iter().filter(|s| s.is_singing()).count(),
        transcript_source: project.meta.transcript_source.clone(),
        synthesized_segments: output.synthesized,
        reused_segments: output.reused,
        unrecognized_speech: output.unrecognized.clone(),
        segments: output.segments,
        elapsed_secs: started.elapsed().as_secs(),
    };
    on_event(JobEvent::Done(result.clone()));
    Ok(result)
}

/// Põe o processo em prioridade "abaixo do normal": a dublagem usa a máquina
/// inteira por minutos, e assim o resto do sistema continua respondendo.
/// Vale para as threads de inferência e para os processos Python filhos.
fn lower_process_priority() {
    #[cfg(unix)]
    unsafe {
        // nice +5: ainda rápido, mas cede para o que o usuário estiver fazendo.
        let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 5);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS};
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("cancelado");
    }
    Ok(())
}

pub fn sanitize(s: &str) -> String {
    let c: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    c.chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_dubbing_backs_up_the_review_and_starts_a_new_cast() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path();
        let meta = ProjectMeta {
            format: project::FORMAT_VERSION,
            dub_version: "teste".into(),
            title: "teste".into(),
            request: JobRequest::default(),
            video: "video.mp4".into(),
            audio: "audio.wav".into(),
            audio_hq: None,
            voice_path: "voz.wav".into(),
            background_path: None,
            separated: false,
            ducked: true,
            output: Some(work.join("saida.mp4")),
            transcript_source: "áudio".into(),
            unrecognized: Vec::new(),
            pending_changes: false,
        };
        let mut segment = Segment::new(0, 0.0, 1.0, "source");
        segment.speaker = Some(dub_core::Speaker("falante-1".into()));
        segment.target_text = Some("tradução".into());
        let output = dub_core::pipeline::DubOutput {
            mixed_wav: work.join("mix.wav"),
            voice_wav: work.join("dublada.wav"),
            background_wav: None,
            segments: vec![segment.clone()],
            srt: work.join("saida.srt"),
            srt_source: work.join("source.srt"),
            project_segments: vec![segment],
            dub_ends: vec![(0, 1.4)],
            voice_path: work.join("voz.wav"),
            separated: false,
            ducked: true,
            unrecognized: Vec::new(),
            synthesized: 1,
            reused: 0,
        };
        let mut events = Vec::new();
        let mut save = || save_project(work, meta.clone(), &output, "voz_a".into(), |_| None, &mut |e| events.push(e));
        save().unwrap();
        assert!(!work.join("backup").exists());

        let mut old = Project::load(work).unwrap();
        old.rename("1", "Marcus").unwrap();
        old.set_text("1", "tradução revisada").unwrap();
        old.set_voice("1", "voz_b", &[]).unwrap();
        old.confirm("1").unwrap();
        old.save().unwrap();
        let files = [project::PROJECT_FILE, project::CHARACTERS_FILE, project::SEGMENTS_FILE];
        let before = files.map(|name| std::fs::read(work.join(name)).unwrap());

        // Se a cópia não puder ser feita, os JSON anteriores ficam intactos.
        std::fs::write(work.join("backup"), "bloqueado").unwrap();
        assert!(save().is_err());
        assert_eq!(files.map(|name| std::fs::read(work.join(name)).unwrap()), before);
        std::fs::remove_file(work.join("backup")).unwrap();

        save().unwrap();
        let backup = std::fs::read_dir(work.join("backup")).unwrap().next().unwrap().unwrap().path();
        assert!(backup.file_name().unwrap().to_str().unwrap().parse::<u64>().is_ok());
        assert_eq!(files.map(|name| std::fs::read(backup.join(name)).unwrap()), before);
        let new = Project::load(work).unwrap();
        assert_eq!(new.characters[0].name, "Personagem 1");
        assert_eq!(new.characters[0].voice_id.as_deref(), Some("voz_a"));
        assert_eq!(new.lines[0].segment.target_text.as_deref(), Some("tradução"));
        assert!(!new.lines[0].reviewed);

        save().unwrap();
        assert_eq!(std::fs::read_dir(work.join("backup")).unwrap().count(), 2);
        assert_eq!(files.map(|name| std::fs::read(backup.join(name)).unwrap()), before);
        assert!(events.iter().any(|e| matches!(e, JobEvent::Status { message } if message.contains(&*backup.to_string_lossy()))));
    }
}
