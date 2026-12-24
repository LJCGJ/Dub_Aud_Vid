//! Comandos chamados pelo frontend (`invoke`). Operações longas rodam em thread
//! própria e reportam por eventos: `job-event`, `models-progress`, `models-done`.

use crate::settings::{self, Settings};
use crate::state::{AppState, RunningJob};
use dub_runtime::{DoctorReport, EngineChoice, JobEvent, JobRequest, Quality};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type CmdResult<T> = Result<T, String>;

#[tauri::command]
pub fn doctor() -> DoctorReport {
    dub_runtime::doctor()
}

#[tauri::command]
pub fn list_models() -> Vec<dub_runtime::doctor::ModelStatus> {
    dub_runtime::doctor().models
}

#[tauri::command]
pub fn voices_available() -> Vec<String> {
    dub_runtime::doctor().models.into_iter().filter(|m| m.kind == "voices" && m.installed).map(|m| m.name).collect()
}

#[derive(Debug, Clone, Serialize)]
struct ModelsProgress {
    name: String,
    file: String,
    downloaded: u64,
    total: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
struct ModelsDone {
    ok: bool,
    message: String,
}

fn resolve_quality(quality: &str) -> CmdResult<Quality> {
    if quality.trim().eq_ignore_ascii_case("auto") {
        let backend = dub_core::Backend::detect()
            .with_compiled_gpu(dub_runtime::doctor::whisper_gpu_compiled(), dub_runtime::doctor::tts_gpu_compiled());
        Ok(dub_runtime::recommend_quality(&backend).value)
    } else {
        quality.parse()
    }
}

#[derive(Serialize)]
pub struct LevelModel {
    name: String,
    size_mb: u32,
    installed: bool,
}

#[tauri::command]
pub fn level_models(quality: String) -> CmdResult<Vec<LevelModel>> {
    Ok(dub_runtime::models_for(resolve_quality(&quality)?)?
        .into_iter()
        .map(|m| LevelModel {
            size_mb: m.total_mb(),
            installed: dub_models::status(&m) != dub_models::InstallStatus::Missing,
            name: m.name,
        })
        .collect())
}

/// Baixa os modelos pedidos ou, com a lista vazia, os do nível informado.
#[tauri::command]
pub fn download_models(app: AppHandle, state: State<'_, AppState>, names: Vec<String>, quality: Option<String>) -> CmdResult<()> {
    let entries: Vec<dub_models::ModelEntry> = if names.is_empty() {
        match quality {
            Some(q) => dub_runtime::models_for(resolve_quality(&q)?)?,
            None => dub_models::defaults(),
        }
    } else {
        names
            .iter()
            .map(|n| dub_models::find(n).ok_or_else(|| format!("'{n}' não está no catálogo")))
            .collect::<Result<Vec<_>, _>>()?
    };
    if state.downloading.swap(true, Ordering::SeqCst) {
        return Err("já existe um download em andamento".into());
    }

    std::thread::Builder::new()
        .name("dub-models".into())
        .spawn(move || {
            let mut failed = Vec::new();
            for m in &entries {
                let name = m.name.clone();
                let app2 = app.clone();
                let r = dub_models::install(m, move |p| {
                    let _ = app2.emit(
                        "models-progress",
                        ModelsProgress { name: name.clone(), file: p.file, downloaded: p.downloaded, total: p.total },
                    );
                });
                if let Err(e) = r {
                    failed.push(format!("{}: {e}", m.name));
                }
            }
            let st = app.state::<AppState>();
            st.downloading.store(false, Ordering::SeqCst);
            let _ = app.emit(
                "models-done",
                ModelsDone {
                    ok: failed.is_empty(),
                    message: if failed.is_empty() { "modelos instalados".into() } else { failed.join("\n") },
                },
            );
        })
        .inspect_err(|_| state.downloading.store(false, Ordering::SeqCst))
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Parâmetros que a tela de dublagem manda (o resto vem das configurações).
#[derive(Debug, Clone, Deserialize)]
pub struct StartArgs {
    pub source: String,
    pub voice: Option<String>,
    pub whisper_model: Option<String>,
    pub output_dir: Option<PathBuf>,
}

#[tauri::command]
pub fn start_dub(app: AppHandle, state: State<'_, AppState>, args: StartArgs) -> CmdResult<()> {
    {
        let job = state.job.lock().map_err(|_| "estado inconsistente")?;
        if job.is_some() {
            return Err("já existe uma dublagem em andamento".into());
        }
    }
    let s = state.settings.lock().map_err(|_| "estado inconsistente")?.clone();
    let source = args.source.trim().to_string();
    if source.is_empty() {
        return Err("informe um arquivo ou URL".into());
    }

    let is_url = source.starts_with("http://") || source.starts_with("https://");
    let output_dir = args.output_dir.or(s.output_dir.clone()).or_else(|| if is_url { dirs_videos() } else { None });
    let req = JobRequest {
        source,
        output: None,
        output_dir,
        work_dir: Some(work_root(&app).join(dub_runtime::job::sanitize(&chrono_like_stamp()))),
        source_lang: if s.source_lang.is_empty() { None } else { Some(s.source_lang.clone()) },
        target_lang: s.target_lang.clone(),
        force_cpu: s.force_cpu,
        performance: s.performance,
        device_mode: s.device_mode,
        engines: EngineChoice {
            whisper_model: args.whisper_model.unwrap_or(s.whisper_model.clone()),
            voice: Some(args.voice.unwrap_or(s.voice.clone())),
            translator_model: s.translator_model.clone(),
            separate: s.separate,
            separator_model: None,
            voice_male: None,
            voice_female: None,
            diarize: s.diarize,
            ..EngineChoice::default()
        },
        keep_original_audio: s.keep_original_audio,
        embed_subtitles: s.embed_subtitles,
        background_gain: s.background_gain,
        max_speed: s.max_speed,
        ffmpeg_stretch: false,
        content: s.content,
        subtitles: None,
        online_subtitles: s.online_subtitles,
        screen_text: true,
    };

    let cancel = Arc::new(AtomicBool::new(false));
    *state.job.lock().map_err(|_| "estado inconsistente")? = Some(RunningJob { cancel: cancel.clone() });

    let open_when_done = s.open_when_done;
    std::thread::Builder::new()
        .name("dub-job".into())
        .spawn(move || {
            let app_ev = app.clone();
            let result = dub_runtime::run_video_job(&req, cancel, |ev| {
                let _ = app_ev.emit("job-event", &ev);
            });
            match result {
                Ok(r) => {
                    if open_when_done {
                        if let Some(dir) = r.video.parent() {
                            let _ = app.opener().reveal_item_in_dir(dir.join(r.video.file_name().unwrap_or_default()));
                        }
                    }
                }
                Err(e) => {
                    let _ = app.emit("job-event", JobEvent::Error { message: format!("{e:#}") });
                }
            }
            if let Ok(mut j) = app.state::<AppState>().job.lock() {
                *j = None;
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn cancel_dub(state: State<'_, AppState>) -> CmdResult<()> {
    let job = state.job.lock().map_err(|_| "estado inconsistente")?;
    match job.as_ref() {
        Some(j) => {
            j.cancel.store(true, Ordering::Relaxed);
            Ok(())
        }
        None => Err("nenhuma dublagem em andamento".into()),
    }
}

#[tauri::command]
pub fn job_running(state: State<'_, AppState>) -> bool {
    state.job.lock().map(|j| j.is_some()).unwrap_or(false)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> CmdResult<Settings> {
    state.settings.lock().map(|s| s.clone()).map_err(|_| "estado inconsistente".into())
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> CmdResult<()> {
    settings::save(&app, &settings)?;
    *state.settings.lock().map_err(|_| "estado inconsistente")? = settings;
    Ok(())
}

#[tauri::command]
pub fn pick_video(app: AppHandle) -> Option<PathBuf> {
    app.dialog()
        .file()
        .add_filter("Vídeos", &["mp4", "mkv", "mov", "webm", "avi", "m4v"])
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
}

#[tauri::command]
pub fn pick_comparison(app: AppHandle) -> Option<PathBuf> {
    app.dialog()
        .file()
        .add_filter(
            "Áudio ou vídeo",
            &["wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", "mp4", "mkv", "mov", "webm", "avi", "m4v"],
        )
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
}

#[tauri::command]
pub async fn comparison_pcm(path: PathBuf, track: u8, start: f64, duration: f64) -> CmdResult<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || {
        dub_runtime::Ffmpeg::locate()
            .and_then(|ff| ff.comparison_pcm(&path, track, start, duration))
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn comparison_voices(
    original: PathBuf,
    dubbed: PathBuf,
    track: u8,
    start: f64,
    duration: f64,
) -> CmdResult<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || {
        dub_runtime::comparison::voices(&original, &dubbed, track, start, duration)
            .map(tauri::ipc::Response::new)
            .map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn pick_folder(app: AppHandle) -> Option<PathBuf> {
    app.dialog().file().blocking_pick_folder().and_then(|f| f.into_path().ok())
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> CmdResult<()> {
    app.opener().open_path(path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_path(app: AppHandle, path: String) -> CmdResult<()> {
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

// --- projeto: personagens, falas e redublagem --------------------------------------

#[derive(Serialize)]
pub struct VoiceView {
    name: String,
    female: bool,
}

#[derive(Serialize)]
pub struct LineView {
    segment_id: String,
    number: usize,
    start: f64,
    end: f64,
    text: String,
    source: String,
    character_id: Option<String>,
    pending_audio: bool,
    needs_review: bool,
    similarity: Option<f32>,
    singing: bool,
}

/// O que a tela de personagens mostra de um projeto.
#[derive(Serialize)]
pub struct ProjectView {
    dir: PathBuf,
    title: String,
    original: PathBuf,
    output: Option<PathBuf>,
    characters: Vec<dub_runtime::CharacterSummary>,
    lines: Vec<LineView>,
    voices: Vec<VoiceView>,
    /// Há edição que o vídeo exportado ainda não tem (inclui fala tirada).
    pending: bool,
    /// Quantas decisões o Dub tomou sem ter certeza e ninguém respondeu.
    doubts: usize,
}

/// Uma edição no cadastro do projeto.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ProjectEdit {
    Rename { character: String, name: String },
    Voice { character: String, voice: String },
    Assign { line: String, character: String },
    Confirm { line: String },
    Text { line: String, text: String },
    Add { name: String, voice: Option<String> },
}

fn project_view(p: &dub_runtime::Project) -> ProjectView {
    ProjectView {
        dir: p.dir.clone(),
        title: p.meta.title.clone(),
        original: if p.video().is_file() { p.video() } else { p.audio_hq().filter(|f| f.is_file()).unwrap_or_else(|| p.audio()) },
        output: p.meta.output.clone(),
        pending: p.has_pending(),
        doubts: dub_runtime::doubts::doubts(p).len(),
        characters: p.summaries(),
        lines: p
            .lines
            .iter()
            .map(|l| LineView {
                segment_id: l.segment_id.clone(),
                number: l.segment.index + 1,
                start: l.segment.start,
                end: l.segment.end,
                text: l.segment.target_text.clone().unwrap_or_default(),
                source: l.segment.source_text.clone(),
                character_id: l.character_id.clone(),
                pending_audio: l.pending_audio,
                needs_review: l.needs_review(),
                similarity: l.segment.speaker_similarity,
                singing: l.segment.is_singing(),
            })
            .collect(),
        voices: dub_runtime::installed_voices()
            .into_iter()
            .map(|name| VoiceView { female: dub_runtime::voices::gender_of(&name) == dub_core::Gender::Female, name })
            .collect(),
    }
}

#[tauri::command]
pub fn project_open(dir: PathBuf) -> CmdResult<ProjectView> {
    dub_runtime::Project::load(&dir).map(|p| project_view(&p)).map_err(|e| format!("{e:#}"))
}

/// Aplica uma edição e devolve o projeto atualizado. Nenhuma edição gera
/// áudio: isso é com a redublagem, que refaz só o que a edição invalidou.
#[tauri::command]
pub fn project_edit(dir: PathBuf, edit: ProjectEdit) -> CmdResult<ProjectView> {
    let run = || -> anyhow::Result<ProjectView> {
        let _lock = dub_runtime::project::ProjectLock::acquire(&dir)?;
        let mut p = dub_runtime::Project::load(&dir)?;
        let known = dub_runtime::installed_voices();
        match &edit {
            ProjectEdit::Rename { character, name } => p.rename(character, name)?,
            ProjectEdit::Voice { character, voice } => p.set_voice(character, voice, &known)?,
            ProjectEdit::Assign { line, character } => p.assign(line, character)?,
            ProjectEdit::Confirm { line } => p.confirm(line)?,
            ProjectEdit::Text { line, text } => p.set_text(line, text)?,
            ProjectEdit::Add { name, voice } => {
                p.add_character(name, voice.as_deref(), &known)?;
            }
        }
        p.save()?;
        Ok(project_view(&p))
    };
    run().map_err(|e| format!("{e:#}"))
}

/// Nota de semelhança de cada personagem (voz original × dublada).
#[tauri::command]
pub async fn character_scores(dir: PathBuf) -> CmdResult<Vec<dub_runtime::scoring::CharacterScore>> {
    tauri::async_runtime::spawn_blocking(move || dub_runtime::scoring::characters(&dir).map_err(|e| format!("{e:#}")))
        .await
        .map_err(|e| e.to_string())?
}

/// As decisões em que o Dub não teve certeza, e o áudio para ouvi-las.
#[derive(Serialize)]
pub struct DoubtsView {
    /// O áudio original do projeto, de onde saem os trechos para ouvir.
    pub audio: PathBuf,
    pub doubts: Vec<dub_runtime::doubts::Doubt>,
}

#[tauri::command]
pub fn project_doubts(dir: PathBuf) -> CmdResult<DoubtsView> {
    dub_runtime::storage::ready(&dir).map_err(|e| format!("{e:#}"))?;
    let p = dub_runtime::Project::load(&dir).map_err(|e| format!("{e:#}"))?;
    Ok(DoubtsView { audio: p.audio_hq().unwrap_or_else(|| p.audio()), doubts: dub_runtime::doubts::doubts(&p) })
}

#[derive(Serialize)]
pub struct AnswerResult {
    /// A resposta muda o áudio: é preciso redublar.
    pub changed: bool,
    pub doubts: Vec<dub_runtime::doubts::Doubt>,
}

/// Grava a resposta de uma pergunta. Não gera áudio: a redublagem refaz só
/// as falas que as respostas mudaram.
#[tauri::command]
pub fn project_answer(dir: PathBuf, doubt: String, choice: String) -> CmdResult<AnswerResult> {
    let run = || -> anyhow::Result<AnswerResult> {
        let _lock = dub_runtime::project::ProjectLock::acquire(&dir)?;
        let mut p = dub_runtime::Project::load(&dir)?;
        let changed = dub_runtime::doubts::answer(&mut p, &doubt, &choice, &dub_runtime::doubts::installed_voices_by_gender())?;
        p.save()?;
        Ok(AnswerResult { changed, doubts: dub_runtime::doubts::doubts(&p) })
    };
    run().map_err(|e| format!("{e:#}"))
}

/// Ondas da voz do ator e da dublagem, para ver onde não encaixam.
#[tauri::command]
pub async fn project_wave(dir: PathBuf) -> CmdResult<dub_runtime::wave::Wave> {
    tauri::async_runtime::spawn_blocking(move || dub_runtime::wave::wave(&dir).map_err(|e| format!("{e:#}")))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tuning_preview(dir: PathBuf, character: String, reset: bool) -> CmdResult<dub_runtime::tuning::Preview> {
    tauri::async_runtime::spawn_blocking(move || {
        dub_runtime::tuning::preview(&dir, &character, reset).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn project_redub(
    app: AppHandle,
    state: State<'_, AppState>,
    dir: PathBuf,
    change: Option<dub_runtime::tuning::Change>,
) -> CmdResult<()> {
    {
        let job = state.job.lock().map_err(|_| "estado inconsistente")?;
        if job.is_some() {
            return Err("já existe uma dublagem em andamento".into());
        }
    }
    let force_cpu = state.settings.lock().map_err(|_| "estado inconsistente")?.force_cpu;
    let cancel = Arc::new(AtomicBool::new(false));
    *state.job.lock().map_err(|_| "estado inconsistente")? = Some(RunningJob { cancel: cancel.clone() });
    let req = dub_runtime::RedubRequest { project: dir, output: None, force_cpu };
    std::thread::Builder::new()
        .name("dub-redub".into())
        .spawn(move || {
            let app_ev = app.clone();
            let result = dub_runtime::job::redub_with_change(&req, change.as_ref(), cancel, |ev| {
                let _ = app_ev.emit("job-event", &ev);
            });
            if let Err(e) = result {
                let _ = app.emit("job-event", JobEvent::Error { message: format!("{e:#}") });
            }
            if let Ok(mut j) = app.state::<AppState>().job.lock() {
                *j = None;
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

// --- helpers --------------------------------------------------------------------

/// Pasta de trabalho do app (arquivos intermediários), fora da pasta de saída.
fn work_root(app: &AppHandle) -> PathBuf {
    app.path().app_cache_dir().unwrap_or_else(|_| std::env::temp_dir().join("dub")).join("work")
}

fn dirs_videos() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let v = PathBuf::from(&home).join("Videos");
    Some(if v.is_dir() { v } else { PathBuf::from(home) })
}

/// Carimbo simples para nomear a pasta de trabalho sem puxar o crate chrono.
fn chrono_like_stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("job_{secs}")
}
