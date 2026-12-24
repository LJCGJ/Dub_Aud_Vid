mod ask_cmd;
mod compare_cmd;
mod models_cmd;
mod project_cmd;
mod screen_text_cmd;
mod storage_cmd;
mod tone_cmd;
mod wizard;

use dub_runtime::{engines, JobEvent, JobRequest};

use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use dub_core::{Progress, Stage};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "dub", version, about = "Dublagem automática de vídeos com IA (EN → PT-BR)")]
struct Cli {
    /// Mais logs (-v info, -vv debug)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,
    /// Sem subcomando, abre o assistente interativo (menus com as setas).
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Dubla um vídeo local ou URL do YouTube (sem argumentos: assistente interativo)
    Video(Box<VideoArgs>),
    /// Mostra o hardware detectado e as ferramentas encontradas
    Doctor,
    /// Lista e baixa modelos (whisper, vozes, tradutores)
    Models(models_cmd::ModelsArgs),
    /// Revisa personagens, vozes e falas de um vídeo já dublado e redubla só o que mudou
    Project(project_cmd::ProjectArgs),
    /// Compara dois arquivos ou uma fala do projeto, com relatório A/B opcional
    Compare(compare_cmd::CompareArgs),
    /// Diz o tom de uma faixa: grave, média ou aguda, em Hz e em nota musical
    Tone(tone_cmd::ToneArgs),
    /// Lê a legenda que o vídeo mostra na tela e lista as falas (em teste)
    ScreenText(screen_text_cmd::ScreenTextArgs),
}

#[derive(Args)]
struct VideoArgs {
    /// Caminho do vídeo ou URL (omita para o assistente perguntar)
    source: Option<String>,
    /// Abre o assistente interativo mesmo com argumentos (as respostas sobrescrevem as flags)
    #[arg(short, long)]
    interactive: bool,
    /// Arquivo de saída (padrão: <título>.dub.pt-BR.mp4)
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Idioma de origem (vazio = detectar)
    #[arg(long, default_value = "en")]
    from: String,
    /// Idioma de destino
    #[arg(long, default_value = "pt-BR")]
    to: String,
    /// Diretório de trabalho (padrão: ./dub_work/<título>)
    #[arg(long)]
    work_dir: Option<PathBuf>,
    /// Força CPU mesmo com GPU disponível (atalho para --device cpu)
    #[arg(long)]
    cpu: bool,
    /// Onde rodar: auto (decide pelo hardware) | cpu | gpu | split (whisper na CPU, voz na GPU)
    #[arg(long, default_value = "auto")]
    device: dub_core::DeviceMode,
    /// Uso do hardware: eco (metade dos núcleos, sem GPU) | balanced (deixa folga; padrão) | max
    #[arg(long, default_value = "balanced")]
    performance: dub_core::Performance,

    /// Implementação da transcrição: auto | native (whisper.cpp) | python (faster-whisper)
    #[arg(long, default_value = "auto")]
    transcriber: engines::Impl,
    /// Qualidade, como num jogo: auto (o nível mais alto que a máquina aguenta; padrão) |
    /// minimo | medio | alto | ultra. Define o modelo do whisper e a separação de voz e
    /// fundo; --whisper-model e --no-separate, se passados, valem mais que o nível
    #[arg(long, default_value = "auto")]
    quality: String,
    /// Modelo whisper: tiny, base, small, medium, large-v3 (nome ou caminho do ggml-*.bin).
    /// Sem isso, vale o do nível de qualidade
    #[arg(long)]
    whisper_model: Option<String>,
    /// Implementação da tradução: auto | native (CTranslate2) | python (marian/nllb via transformers)
    #[arg(long, default_value = "auto")]
    translator: engines::Impl,
    /// Modelo de tradução: nativo → pasta CT2 (padrão opus-mt-tc-big-en-pt-ct2-int8); python → marian | nllb
    #[arg(long)]
    translator_model: Option<String>,
    /// Engine de voz: piper | kokoro | xtts
    #[arg(long, default_value = "piper")]
    tts: String,
    /// Implementação do TTS (só para piper): auto | native (ONNX Runtime) | python
    #[arg(long, default_value = "auto")]
    tts_impl: engines::Impl,
    /// Voz: auto (masculina/feminina por trecho) | pt_BR-faber-medium… (Piper) | pf_dora, pm_alex, pm_santa (Kokoro) | caminho .onnx
    #[arg(long, default_value = "auto")]
    voice: Option<String>,
    /// Com --voice auto: voz usada nos trechos masculinos
    #[arg(long, default_value = "pt_BR-faber-medium")]
    voice_male: String,
    /// Com --voice auto: voz usada nos trechos femininos
    #[arg(long, default_value = "pf_dora")]
    voice_female: String,
    /// Usa o ffmpeg (atempo) em vez do WSOLA nativo para ajustar a duração
    #[arg(long)]
    ffmpeg_stretch: bool,
    /// Desliga a separação voz/instrumental (a música fica só abaixada sob a fala)
    #[arg(long)]
    no_separate: bool,
    /// Modelo de separação: Kim_Vocal_2 (padrão), UVR-MDX-NET-Inst_HQ_3, caminho .onnx ou "demucs" (Python)
    #[arg(long)]
    separator_model: Option<String>,
    /// Desliga a identificação de falantes
    #[arg(long)]
    no_diarize: bool,
    /// Não manter o áudio original como segunda faixa
    #[arg(long)]
    no_original_track: bool,
    /// Não embutir legenda
    #[arg(long)]
    no_subtitles: bool,
    /// Volume do fundo original (0–1)
    #[arg(long, default_value_t = 0.9)]
    background_gain: f32,
    /// Velocidade máxima da fala dublada para caber no tempo
    #[arg(long, default_value_t = 1.35)]
    max_speed: f32,
    /// Tipo de conteúdo: speech (dubla tudo, inclusive canto — padrão), auto
    /// (mantém o canto original e dubla a fala) ou music (mantém o canto e
    /// dubla só fala a seco; tradução na legenda)
    #[arg(long, default_value = "speech")]
    content: dub_core::ContentMode,
    /// Quando o Dub não tiver certeza (de quem é uma fala, se a voz é de
    /// homem ou de mulher, se uma fala repetida é erro): auto decide sozinho;
    /// manual dubla e depois pergunta, deixando ouvir cada trecho
    #[arg(long, value_enum, default_value_t = ask_cmd::Decisions::Auto)]
    decisions: ask_cmd::Decisions,
    /// Legenda SRT/VTT no idioma original, no lugar da transcrição por áudio
    #[arg(long)]
    subs: Option<PathBuf>,
    /// Não buscar a legenda do próprio vídeo no YouTube (usa sempre o whisper)
    #[arg(long)]
    no_online_subs: bool,
    /// Não ler a legenda que o vídeo mostra na tela (fica só a transcrição)
    #[arg(long)]
    no_screen_text: bool,
    /// Usa engines falsas (teste do pipeline sem modelos)
    #[arg(long, hide = true)]
    mock: bool,
}

fn main() -> Result<()> {
    // Console do Windows em UTF-8, senão acentos saem como "Ã£".
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleOutputCP(65001);
    }
    let cli = Cli::parse();
    let level = match cli.verbose {
        0 => "warn",
        1 => "info",
        _ => "debug",
    };
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level)))
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();

    match cli.cmd {
        None => {
            // Argumentos padrão de `dub video`, preenchidos pelo assistente.
            #[derive(Parser)]
            struct Only {
                #[command(flatten)]
                v: VideoArgs,
            }
            let mut a = Only::parse_from(["dub"]).v;
            apply_wizard(&mut a, None)?;
            video(a)
        }
        Some(Cmd::Doctor) => doctor(),
        Some(Cmd::Models(args)) => models_cmd::run(args),
        Some(Cmd::Compare(args)) => compare_cmd::run(args),
        Some(Cmd::Tone(args)) => tone_cmd::run(args),
        Some(Cmd::ScreenText(args)) => screen_text_cmd::run(args),
        Some(Cmd::Project(args)) => project_cmd::run(args),
        Some(Cmd::Video(args)) => {
            let mut a = *args;
            if a.source.is_none() || a.interactive {
                let initial = a.source.clone();
                apply_wizard(&mut a, initial)?;
            }
            video(a)
        }
    }
}

/// Preenche os argumentos com as respostas do assistente.
fn apply_wizard(a: &mut VideoArgs, initial: Option<String>) -> Result<()> {
    let c = wizard::run(initial)?;
    a.source = Some(c.source);
    a.device = c.device;
    a.performance = c.performance;
    a.quality = c.quality.id().to_string();
    a.whisper_model = Some(c.whisper_model);
    a.voice = Some(c.voice);
    a.content = c.content;
    a.decisions = c.decisions;
    if a.out.is_none() {
        a.out = c.out;
    }
    Ok(())
}

fn doctor() -> Result<()> {
    let r = dub_runtime::doctor();
    println!("Hardware");
    println!("  dispositivo preferido: {}", r.device);
    println!("  disponíveis:           {}", r.devices.join(", "));
    println!("  threads de CPU:        {}", r.cpu_threads);
    if let Some(g) = &r.gpu_name {
        println!(
            "  GPU:                   {g}{}{}",
            r.gpu_vram_mb.map(|v| format!(" ({v} MB VRAM)")).unwrap_or_default(),
            if r.gpu_integrated { " — integrada, divide a RAM com o sistema" } else { "" }
        );
    }
    println!(
        "  backends de GPU:       {}",
        if r.gpu_backends.is_empty() { "nenhum neste build (tudo em CPU)".to_string() } else { r.gpu_backends.join(", ") }
    );
    if let (Some(t), Some(f)) = (r.ram_total_mb, r.ram_free_mb) {
        println!("  RAM:                   {:.1} GB livres de {:.1} GB", f as f64 / 1024.0, t as f64 / 1024.0);
    }
    println!("  plano automático:");
    for p in &r.plan {
        println!("    {:<22} → {:<9} {}", p.role.label(), p.device.to_string(), p.reason);
    }
    if let Some(rec) = &r.recommended {
        println!("  recomendado para esta máquina:");
        println!("    onde processar:        {} — {}", rec.device.value, rec.device.reason);
        println!("    uso do hardware:       {:?} — {}", rec.performance.value, rec.performance.reason);
        println!("    qualidade:             {} — {}", rec.quality.value.label(), rec.quality.reason);
        for l in &rec.quality_levels {
            println!(
                "      {:<7} whisper {:<20} {:<22} {}",
                l.preset.label,
                l.preset.whisper_model,
                if l.preset.separate { "separa voz e fundo" } else { "sem separação" },
                match &l.blocked {
                    Some(why) => format!("✗ {why}"),
                    None => "✔ esta máquina aguenta".into(),
                }
            );
        }
        println!("    modelo do whisper:     {} — {}", rec.whisper_model.value, rec.whisper_model.reason);
        println!("    voz:                   {} — {}", rec.voice.value, rec.voice.reason);
    }
    let print = |t: &dub_runtime::ToolStatus| println!("  {:<26} {} {}", t.name, if t.ok { "ok   " } else { "FALTA" }, t.detail);
    println!("\nFerramentas");
    r.tools.iter().for_each(print);
    println!("\nEngines nativas{}", if r.native_enabled { "" } else { " (desligadas neste build)" });
    r.native.iter().for_each(print);
    println!("\nModelos instalados");
    // Todos os tipos do catálogo, na ordem em que ele os lista: a separação,
    // o Kokoro e a identificação de falantes também são modelos instalados.
    let mut kinds: Vec<&str> = Vec::new();
    for m in &r.models {
        if !kinds.contains(&m.kind.as_str()) {
            kinds.push(&m.kind);
        }
    }
    for kind in kinds {
        let names: Vec<&str> = r.models.iter().filter(|m| m.kind == kind && m.installed).map(|m| m.name.as_str()).collect();
        println!(
            "  {:<10} {}",
            kind,
            if names.is_empty() { "(nenhum) — rode: dub models download".to_string() } else { names.join(", ") }
        );
    }
    println!(
        "\n{}",
        if r.ready_native {
            "✔ pronto para dublar sem Python"
        } else {
            "⚠ ainda falta algo para o fluxo 100% nativo (veja acima)"
        }
    );
    Ok(())
}

fn video(a: VideoArgs) -> Result<()> {
    // Nível de qualidade: "auto" é o mais alto que a máquina aguenta agora.
    let mode = if a.cpu { dub_core::DeviceMode::Cpu } else { a.device };
    let backend = dub_core::Backend::detect()
        .with_performance(a.performance)
        .with_mode(mode)
        .with_compiled_gpu(dub_runtime::doctor::whisper_gpu_compiled(), dub_runtime::doctor::tts_gpu_compiled());
    let (quality, why) = if a.quality.trim().eq_ignore_ascii_case("auto") {
        let r = dub_runtime::recommend_quality(&backend);
        (r.value, format!("automático: {}", r.reason))
    } else {
        let q: dub_runtime::Quality = a.quality.parse().map_err(anyhow::Error::msg)?;
        let why = match q.fits(&backend) {
            Ok(()) => "escolhido".to_string(),
            Err(e) => format!("escolhido; atenção: este nível {e}, pode ficar lento ou faltar memória"),
        };
        (q, why)
    };
    let mut choice = engines::EngineChoice { separate: !a.no_separate, ..Default::default() };
    quality.apply(&mut choice, false, a.no_separate);
    // O Mínimo usa um modelo só de inglês. Só vale quando a origem é
    // declaradamente inglês; outro idioma, ou idioma a detectar, pede o multilíngue.
    let english = a.from.trim().to_lowercase().starts_with("en");
    if choice.whisper_model.ends_with(".en") && !english {
        choice.whisper_model = "small".into();
    }
    let preset = quality.preset();
    let whisper_model = a.whisper_model.clone().unwrap_or(choice.whisper_model);
    let separate = choice.separate;
    // O que roda de fato pode diferir do nível: o rótulo diz.
    let mut custom: Vec<String> = Vec::new();
    if whisper_model != preset.whisper_model {
        custom.push(format!("transcrição {whisper_model}"));
    }
    if separate != preset.separate {
        custom.push(if separate { "com separação".into() } else { "sem separação".into() });
    }
    if !a.mock {
        if custom.is_empty() {
            eprintln!("▶ qualidade: {} ({why})", quality.label());
        } else {
            eprintln!("▶ qualidade: {} personalizado — {} ({why})", quality.label(), custom.join(", "));
        }
        if whisper_model.ends_with(".en") && !english {
            eprintln!("  atenção: o modelo {whisper_model} só entende inglês, e a origem não foi declarada como inglês (--from)");
        }
    }
    let decisions = a.decisions;
    let req = JobRequest {
        source: a.source.expect("fonte definida pelo assistente ou pela linha de comando"),
        output: a.out,
        output_dir: None,
        work_dir: a.work_dir,
        source_lang: if a.from.is_empty() { None } else { Some(a.from) },
        target_lang: a.to,
        force_cpu: a.cpu,
        performance: a.performance,
        device_mode: a.device,
        engines: engines::EngineChoice {
            transcriber_impl: a.transcriber,
            whisper_model,
            translator_impl: a.translator,
            translator_model: a.translator_model,
            tts: a.tts,
            tts_impl: a.tts_impl,
            voice: a.voice,
            voice_male: Some(a.voice_male),
            voice_female: Some(a.voice_female),
            separate,
            separator_model: a.separator_model,
            diarize: !a.no_diarize,
            mock: a.mock,
            synth_only: false,
        },
        keep_original_audio: !a.no_original_track,
        embed_subtitles: !a.no_subtitles,
        background_gain: a.background_gain,
        max_speed: a.max_speed,
        ffmpeg_stretch: a.ffmpeg_stretch,
        content: a.content,
        subtitles: a.subs,
        online_subtitles: !a.no_online_subs,
        screen_text: !a.no_screen_text,
    };

    let (tx, rx) = crossbeam_channel::unbounded::<Progress>();
    let ui = std::thread::spawn(move || progress_ui(rx));
    let cancel = Arc::new(AtomicBool::new(false));
    let result = dub_runtime::run_video_job(&req, cancel, |ev| match ev {
        JobEvent::Device { gpu_name, mode, plan, ram_free_mb, .. } => {
            eprintln!(
                "▶ hardware: {}{}  |  modo: {mode}",
                gpu_name.as_deref().unwrap_or("sem GPU detectada"),
                ram_free_mb.map(|m| format!(", {:.1} GB de RAM livre", m as f64 / 1024.0)).unwrap_or_default()
            );
            for p in plan {
                eprintln!("  {:<22} → {:<9} {}", p.role.label(), p.device.to_string(), p.reason);
            }
        }
        JobEvent::Status { message } => eprintln!("▶ {message}…"),
        JobEvent::Opened { title, .. } => eprintln!("▶ vídeo: {title}"),
        JobEvent::Engines { engines } => {
            for e in engines {
                eprintln!(
                    "  {:<12} {} [{}] em {} ({})",
                    e.role,
                    e.name,
                    e.model,
                    e.device,
                    if e.native { "nativa" } else { "python" }
                );
            }
        }
        JobEvent::Progress(p) => {
            let _ = tx.send(p);
        }
        JobEvent::Done(_) | JobEvent::Error { .. } => {}
    });
    drop(ui);
    let r = result?;

    eprintln!("\n✔ pronto em {}m{:02}s", r.elapsed_secs / 60, r.elapsed_secs % 60);
    eprintln!("  vídeo:    {}", r.video.display());
    eprintln!("  legenda:  {} (tradução) e {} (original reconhecido)", r.srt.display(), r.srt_source.display());
    eprintln!("  segmentos: {} (texto original vindo de: {})", r.segments.len(), r.transcript_source);
    if r.sung_segments > 0 {
        eprintln!(
            "  ♪ {} trechos cantados: voz original mantida, tradução só na legenda (--content speech para dublar tudo)",
            r.sung_segments
        );
    }
    let doubtful: Vec<String> = r
        .segments
        .iter()
        .filter(|s| matches!(s.speaker_status, Some(st) if st != dub_core::SpeakerStatus::Confirmed))
        .map(|s| format!("{}:{:02}", s.start as u64 / 60, s.start as u64 % 60))
        .collect();
    if !doubtful.is_empty() {
        eprintln!(
            "  ⚠ {} falas sem certeza do falante, mantidas com o personagem mais parecido (confira em {})",
            doubtful.len(),
            doubtful.join(", ")
        );
    }
    if !r.unrecognized_speech.is_empty() {
        let at: Vec<String> = r
            .unrecognized_speech
            .iter()
            .map(|(a, b)| format!("{}:{:02}–{}:{:02}", *a as u64 / 60, *a as u64 % 60, *b as u64 / 60, *b as u64 % 60))
            .collect();
        eprintln!("  ⚠ há voz, mas quase nenhum texto foi reconhecido em {}: a fala pode ter ficado sem dublagem", at.join(", "));
    }
    if r.reused_segments > 0 {
        eprintln!("  falas: {} geradas, {} reaproveitadas do projeto", r.synthesized_segments, r.reused_segments);
    }
    eprintln!("  projeto: {} (revise com `dub project show \"{}\"`)", r.work_dir.display(), r.work_dir.display());
    eprintln!("  aviso de IA: o vídeo leva nos metadados que a dublagem é sintética; ao publicar, marque também \"conteúdo alterado ou sintético\" na plataforma");
    if r.rushed_segments > 0 {
        eprintln!("  ⚠ {} segmentos acelerados acima de 1.25x (tradução longa)", r.rushed_segments);
    }
    // Modo Manual: o vídeo já está pronto com as decisões do Dub; agora ele
    // pergunta o que ficou em dúvida e refaz só o que as respostas mudarem.
    if decisions == ask_cmd::Decisions::Manual {
        if !dialoguer::console::user_attended() {
            eprintln!(
                "  modo manual sem terminal interativo: ficaram as decisões do Dub. Para responder depois: dub project ask \"{}\"",
                r.work_dir.display()
            );
            return Ok(());
        }
        let changed = ask_cmd::interactive(&r.work_dir)?;
        let redub = dub_runtime::RedubRequest { project: r.work_dir.clone(), output: None, force_cpu: false };
        return project_cmd::after_answers(redub, changed, false);
    }
    Ok(())
}

/// Barras de progresso por etapa, alimentadas pelo canal do pipeline.
pub(crate) fn progress_ui(rx: crossbeam_channel::Receiver<Progress>) {
    let mp = MultiProgress::new();
    let style = ProgressStyle::with_template("{prefix:<12} [{bar:30}] {pos}/{len} {msg}").unwrap().progress_chars("=> ");
    let mut bars: HashMap<Stage, ProgressBar> = HashMap::new();
    let label = |s: Stage| match s {
        Stage::Separate => "separação",
        Stage::Transcribe => "transcrição",
        Stage::Diarize => "falantes",
        Stage::Translate => "tradução",
        Stage::Synthesize => "síntese",
        Stage::Fit => "ajuste",
        Stage::Mix => "mixagem",
        Stage::Done => "concluído",
    };
    for p in rx.iter() {
        if p.stage == Stage::Done {
            break;
        }
        let bar = bars.entry(p.stage).or_insert_with(|| {
            let b = mp.add(ProgressBar::new(p.total.max(1) as u64));
            b.set_style(style.clone());
            b.set_prefix(label(p.stage));
            b
        });
        bar.set_length(p.total.max(1) as u64);
        bar.set_position(p.done as u64);
        if !p.message.is_empty() {
            bar.set_message(p.message.clone());
        }
        if p.done >= p.total {
            bar.finish();
        }
    }
    for b in bars.values() {
        if !b.is_finished() {
            b.finish();
        }
    }
}
