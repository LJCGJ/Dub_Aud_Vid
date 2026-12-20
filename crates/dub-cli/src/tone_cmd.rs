//! `dub tone`: o tom de uma faixa (voz falada, canto ou instrumento solo) em
//! linguagem de leigo — grave, média ou aguda, em Hz e em nota musical.
use anyhow::{ensure, Context, Result};
use clap::Args;
use dub_core::{tone, AudioBuffer};
use dub_runtime::comparison;
use std::path::PathBuf;

#[derive(Args)]
pub struct ToneArgs {
    /// Arquivo de áudio ou vídeo
    file: PathBuf,
    /// Início em segundos
    #[arg(long, default_value_t = 0.0)]
    start: f64,
    /// Janela de 0,05 a 15 segundos
    #[arg(long, default_value_t = 15.0)]
    duration: f64,
    /// Tira a música e os efeitos antes de medir (para canto e gameplay)
    #[arg(long)]
    voices: bool,
    /// Resultado em JSON no stdout
    #[arg(long)]
    json: bool,
}

pub fn run(args: ToneArgs) -> Result<()> {
    ensure!((0.05..=15.0).contains(&args.duration), "a janela vai de 0,05 a 15 segundos");
    let audio = if args.voices {
        // O mesmo separador da comparação; o arquivo entra dos dois lados.
        let bytes = comparison::voices(&args.file, &args.file, 0, args.start, args.duration)?;
        ensure!(bytes.len() >= 16 && bytes.len().is_multiple_of(8), "trecho inválido");
        let half = &bytes[8..8 + (bytes.len() - 8) / 2];
        AudioBuffer::new(48_000, half.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect())
    } else {
        let ff = dub_media::Ffmpeg::locate()?;
        comparison::mono(&ff.comparison_pcm(&args.file, 0, args.start, args.duration).context("ler o arquivo")?)
    };
    let read = tone::summarize(&audio);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "seconds": audio.duration(), "isolated": args.voices, "tone": read })
            )?
        );
        return Ok(());
    }
    match read {
        Some(t) => {
            println!("{}", t.line());
            println!("Variação no trecho: {} semitons.", format!("{:.1}", t.range_semitones).replace('.', ","));
            println!("Confiança: {}.", t.confidence.label());
            if !args.voices && t.confidence != tone::Confidence::Alta {
                println!("Se há música ou efeitos junto, meça de novo com --voices para isolar a voz.");
            }
        }
        None => {
            println!("Não há um tom único para medir neste trecho.");
            println!(
                "O medidor lê uma voz ou um instrumento solo entre {:.0} e {:.0} Hz; vários sons ao mesmo tempo, percussão ou silêncio não têm uma altura só.",
                tone::MIN_HZ,
                tone::MAX_HZ
            );
            if !args.voices {
                println!("Para medir a voz de uma música ou de um gameplay, use --voices.");
            }
        }
    }
    Ok(())
}
