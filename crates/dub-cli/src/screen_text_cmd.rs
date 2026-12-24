//! `dub screen-text`: lê a legenda que o vídeo mostra na tela e lista as
//! falas, com horário e quem fala. Serve para conferir a leitura antes de
//! ela entrar na dublagem.
use anyhow::{bail, Context, Result};
use clap::Args;
use std::path::PathBuf;

#[derive(Args)]
pub struct ScreenTextArgs {
    /// Arquivo de vídeo
    video: PathBuf,
    /// Início do trecho, em segundos
    #[arg(long, default_value_t = 0.0)]
    start: f64,
    /// Duração do trecho, em segundos (padrão: até o fim)
    #[arg(long)]
    duration: Option<f64>,
    /// Grava as falas neste arquivo .srt
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Resultado em JSON no stdout
    #[arg(long)]
    json: bool,
}

#[cfg(not(feature = "native"))]
pub fn run(_args: ScreenTextArgs) -> Result<()> {
    bail!("esta compilação do Dub não inclui o leitor de legenda da tela")
}

#[cfg(feature = "native")]
pub fn run(args: ScreenTextArgs) -> Result<()> {
    use dub_core::screen_subs::to_srt;
    use dub_runtime::screen_subs::{self, Options};

    if !args.video.is_file() {
        bail!("arquivo não encontrado: {}", args.video.display());
    }
    if !screen_subs::model_available() {
        bail!("falta o leitor de legenda da tela. Rode: dub models download ch_PP-OCRv3_rec_infer");
    }
    let ff = dub_media::Ffmpeg::locate()?;
    let opts = Options { start: args.start, duration: args.duration, ..Options::default() };
    let started = std::time::Instant::now();
    let (lines, stats) = screen_subs::read(&ff, &args.video, opts, |_| {}).context("ler a legenda da tela")?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&lines)?);
    } else if lines.is_empty() {
        println!("Nenhuma legenda encontrada na parte de baixo da tela.");
    } else {
        for l in &lines {
            let who = match (&l.label, l.aside) {
                (Some(n), _) => n.clone(),
                (None, true) => "(outra pessoa)".into(),
                (None, false) => "—".into(),
            };
            let color = l.hue.map(|h| format!("cor {h:>3}")).unwrap_or_else(|| "       ".into());
            println!("{:>7.1}–{:<7.1} {:<14} {}  {}", l.start, l.end, who, color, l.text);
        }
        eprintln!(
            "{} falas em {} quadros ({} lidos), {:.0}s",
            lines.len(),
            stats.frames,
            stats.frames_read,
            started.elapsed().as_secs_f64()
        );
    }
    if let Some(out) = &args.out {
        std::fs::write(out, to_srt(&lines)).with_context(|| format!("gravar {}", out.display()))?;
        eprintln!("gravado: {}", out.display());
    }
    Ok(())
}
