//! Comparação curta para terminal, JSON e relatório A/B autônomo.
use anyhow::{ensure, Context, Result};
use clap::Args;
use dub_core::AudioBuffer;
use dub_runtime::{comparison, Project};
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Args)]
pub struct CompareArgs {
    /// Arquivo original (ou vídeo com a faixa original em segundo lugar)
    #[arg(required_unless_present = "project", conflicts_with = "project")]
    original: Option<PathBuf>,
    /// Arquivo dublado. Pode ser omitido com --embedded
    #[arg(required_unless_present_any = ["project", "embedded"], conflicts_with_all = ["project", "embedded"])]
    dubbed: Option<PathBuf>,
    /// Compara a segunda faixa com a primeira do mesmo vídeo
    #[arg(long, conflicts_with = "project")]
    embedded: bool,
    /// Pasta da dublagem
    #[arg(long, requires = "alvo")]
    project: Option<PathBuf>,
    /// Número da legenda ou SEG_0007
    #[arg(long, requires = "project", conflicts_with_all = ["start", "duration"], group = "alvo")]
    line: Option<String>,
    /// Página com as ondas da voz do ator e da dublagem, para ver o encaixe
    #[arg(long, value_name = "ARQUIVO.html", requires = "project", conflicts_with_all = ["start", "duration", "voices", "html", "json"], group = "alvo")]
    wave: Option<PathBuf>,
    /// Nota de semelhança de cada personagem (todas as falas dele juntas)
    #[arg(long, requires = "project", conflicts_with_all = ["start", "duration", "voices", "html"], group = "alvo")]
    characters: bool,
    /// Início em segundos
    #[arg(long)]
    start: Option<f64>,
    /// Janela de 0,05 a 15 segundos (padrão 8)
    #[arg(long)]
    duration: Option<f64>,
    /// Separa com MDX-Net e compara com WeSpeaker
    #[arg(long)]
    voices: bool,
    /// Salva relatório local com áudio, espectrogramas e medidas detalhadas
    #[arg(long)]
    html: Option<PathBuf>,
    /// Resumo numérico em JSON no stdout
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Summary {
    median_hz: Option<f32>,
    /// O tom em linguagem de leigo (mesmo detector de `median_hz`).
    tone: Option<dub_core::tone::ToneSummary>,
    rms_dbfs: Option<f32>,
    peak_dbfs: Option<f32>,
    brightness: Option<f32>,
}

fn summary(audio: &AudioBuffer) -> Summary {
    let db = |x: f32| (x > 0.0).then(|| 20.0 * x.log10());
    Summary {
        median_hz: audio.resampled(16_000).median_f0(),
        tone: dub_core::tone::summarize(audio),
        rms_dbfs: db(audio.rms()),
        peak_dbfs: db(audio.samples.iter().map(|x| x.abs()).fold(0.0, f32::max)),
        brightness: audio.brightness(),
    }
}

fn report(path: &Path, bytes: &[u8], isolated: bool, start: f64, duration: f64) -> Result<()> {
    const INDEX: &str = include_str!("../../../app/ui/index.html");
    const STYLE: &str = include_str!("../../../app/ui/style.css");
    const DSP: &str = include_str!("../../../app/ui/acoustics.js");
    const UI: &str = include_str!("../../../app/ui/compare.js");
    let marker = r#"<div id="ab-report""#;
    let (_, section) = INDEX.split_once(marker).context("painel de comparação ausente")?;
    let (panel, _) = section.split_once("</section>").context("painel de comparação incompleto")?;
    let mode = if isolated { "Vozes isoladas" } else { "Mixagem completa" };
    let mut html = format!(
        r#"<!doctype html><html lang="pt-BR"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Dub · Comparar áudio</title><style>{STYLE}
body {{ display:block; margin:auto; max-width:960px; }} main {{ padding:20px; }}</style>
<body><main><h1>Comparar áudio</h1><p id="ab-status">{mode} · início {start:.3} s · duração {duration:.3} s</p>
{marker}{panel}</main><script>const $ = s => document.querySelector(s);
globalThis.dubReport = {{isolated:{isolated},hex:""#
    );
    // Somente bytes hexadecimais e números entram no documento. Nunca injeta nomes de arquivo ou falas.
    const HEX: &[u8] = b"0123456789abcdef";
    html.reserve(bytes.len() * 2);
    for &b in bytes {
        html.push(HEX[(b >> 4) as usize] as char);
        html.push(HEX[(b & 15) as usize] as char);
    }
    html.push_str("\"};</script><script>");
    html.push_str(DSP);
    html.push_str("</script><script>");
    html.push_str(UI);
    html.push_str("</script></body></html>");
    let mut file = std::fs::File::create_new(path).context("escolha um arquivo HTML novo")?;
    file.write_all(html.as_bytes())?;
    Ok(())
}

/// Nota por personagem: a voz dublada entre o piso e o teto medidos no vídeo.
fn run_characters(dir: &Path, json: bool) -> Result<()> {
    let scores = dub_runtime::scoring::characters(dir)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&scores)?);
        return Ok(());
    }
    let num = |v: Option<f32>| v.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into());
    println!("{:<24} {:<14} {:>7} {:>6} {:>6} {:>6} {:>11}", "Personagem", "Voz", "Falas", "Piso", "Nota", "Teto", "Proximidade");
    for s in &scores {
        let floor = match s.floor {
            Some(v) => format!("{v:.2}"),
            None if s.ceiling.is_some() => format!("{:.2}*", dub_runtime::scoring::DEFAULT_FLOOR),
            None => "—".into(),
        };
        let close = s.closeness.map(|x| format!("{:.0}%", x * 100.0)).unwrap_or_else(|| "—".into());
        println!(
            "{:<24.24} {:<14.14} {:>3}/{:<3} {:>6} {:>6} {:>6} {:>11}",
            s.name,
            s.voice_id,
            s.lines,
            s.total_lines,
            floor,
            num(s.similarity),
            num(s.ceiling),
            close
        );
        if let Some(note) = &s.note {
            println!("  {note}");
        }
    }
    println!();
    println!("Nota: semelhança entre a voz original e a dublada (impressão de voz, −1 a 1).");
    println!("Teto: a voz original contra ela mesma. Piso: contra os outros personagens do vídeo.");
    println!("Proximidade: onde a dublagem fica entre o piso (0%) e o teto (100%).");
    if scores.iter().any(|s| s.floor.is_none() && s.ceiling.is_some()) {
        println!("* Sem outro personagem no vídeo, o piso é o valor padrão.");
    }
    Ok(())
}

/// Ondas do ator e da dublagem numa página que abre sem internet.
fn run_wave(dir: &Path, out: &Path) -> Result<()> {
    anyhow::ensure!(
        out.extension().is_some_and(|e| e.eq_ignore_ascii_case("html")),
        "o arquivo das ondas precisa terminar em .html"
    );
    anyhow::ensure!(!out.exists(), "{} já existe: escolha outro nome", out.display());
    let w = dub_runtime::wave::wave(dir)?;
    std::fs::write(out, dub_runtime::wave::html(&w)?).with_context(|| format!("gravar {}", out.display()))?;
    let secs = |v: f64| format!("{v:.1}").replace('.', ",");
    println!("Ondas gravadas em {}", out.display());
    println!(
        "Só um dos dois falando: {} s em {} trechos. Os dois juntos: {} s.",
        secs(w.mismatch_seconds),
        w.mismatches.len(),
        secs(w.both_seconds)
    );
    let mut worst = w.mismatches.clone();
    worst.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
    for (start, end, who) in worst.iter().take(5) {
        let what = if *who == "ator" { "o ator fala e a dublagem está calada" } else { "a dublagem fala e o ator está calado" };
        println!("  {}:{:04.1}  {} s  {what}", (*start / 60.0) as u32, start % 60.0, secs(end - start));
    }
    Ok(())
}

pub fn run(args: CompareArgs) -> Result<()> {
    if let Some(out) = &args.wave {
        return run_wave(args.project.as_deref().context("informe --project")?, out);
    }
    if args.characters {
        return run_characters(args.project.as_deref().context("informe --project")?, args.json);
    }
    let (a, b, start, duration) = if let Some(dir) = args.project {
        dub_runtime::storage::ready(&dir)?;
        let p = Project::load(&dir)?;
        let line = &p.lines[p.find_line(args.line.as_deref().context("informe --line")?)?];
        let s = &line.segment;
        eprintln!("{} · {} · última exportação", line.segment_id, line.character_id.as_deref().unwrap_or("canto"));
        if s.duration() > 15.0 {
            eprintln!("Comparando os primeiros 15 segundos da fala.");
        }
        if line.pending_audio {
            eprintln!("A exportação ainda não inclui as edições pendentes.");
        }
        let input =
            if p.video().is_file() { p.video() } else { p.audio_hq().filter(|f| f.is_file()).unwrap_or_else(|| p.audio()) };
        (input, p.meta.output.context("projeto sem exportação")?, s.start, s.duration().clamp(0.05, 15.0))
    } else {
        let input = args.original.context("informe o original")?;
        let output = if args.embedded { input.clone() } else { args.dubbed.context("informe a dublagem")? };
        (input, output, args.start.unwrap_or(0.0), args.duration.unwrap_or(8.0))
    };
    let track = u8::from(args.embedded);
    let bytes = if args.voices {
        comparison::voices(&a, &b, track, start, duration)?
    } else {
        let ff = dub_media::Ffmpeg::locate()?;
        let left = comparison::mono(&ff.comparison_pcm(&a, track, start, duration).context("original")?);
        let right = comparison::mono(&ff.comparison_pcm(&b, 0, start, duration).context("dublado")?);
        comparison::packet(0, 0.0, &left.samples, &right.samples)
    };
    ensure!(bytes.len() >= 16 && bytes.len().is_multiple_of(8), "trecho inválido");
    let code = u32::from_le_bytes(bytes[..4].try_into()?);
    let score = f32::from_le_bytes(bytes[4..8].try_into()?);
    let cosine = (args.voices && code == 0).then_some(score);
    let reason = match code {
        1 => Some("Trecho curto ou sem voz suficiente"),
        2 => Some("Instale wespeaker_en_voxceleb_resnet34 para comparar as vozes"),
        3 => Some("Falha no WeSpeaker"),
        _ => None,
    };
    let read = |data: &[u8]| AudioBuffer::new(48_000, data.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect());
    let (x, y) = bytes[8..].split_at((bytes.len() - 8) / 2);
    let (left, right) = (read(x), read(y));
    let seconds = left.duration();
    let (a, b) = (summary(&left), summary(&right));
    if let Some(path) = args.html {
        report(&path, &bytes, args.voices, start, seconds)?;
        eprintln!("Relatório com áudio incorporado: {}", path.display());
    }
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "start": start, "seconds": seconds, "isolated": args.voices, "original": a, "dubbed": b,
                "speaker_cosine": cosine, "warning": reason
            }))?
        );
    } else {
        println!("Início {start:.3} s · {seconds:.3} s em comum");
        let tone_line = |t: &Option<dub_core::tone::ToneSummary>| match t {
            Some(t) => format!("{} · {}", t.line(), t.confidence.label()),
            None => "sem um tom único para medir neste trecho".into(),
        };
        println!("Original: {}", tone_line(&a.tone));
        println!("Dublado:  {}", tone_line(&b.tone));
        if let (Some(x), Some(y)) = (&a.tone, &b.tone) {
            let st = dub_core::tone::semitones(x.median_hz, y.median_hz);
            let side = if st > 0.0 { "mais agudo" } else { "mais grave" };
            println!(
                "O dublado está {} semitons {side} que o original ({:+.0} Hz).",
                format!("{:.1}", st.abs()).replace('.', ","),
                y.median_hz - x.median_hz
            );
        }
        println!();
        println!("{:<22} {:>10} {:>10} {:>10}", "Medida", "Original", "Dublado", "B − A");
        let fmt = |v: Option<f32>| v.map(|x| format!("{x:.3}")).unwrap_or_else(|| "—".into());
        for (name, l, r) in [
            ("F0 mediana (Hz)", a.median_hz, b.median_hz),
            ("RMS (dBFS)", a.rms_dbfs, b.rms_dbfs),
            ("Pico (dBFS)", a.peak_dbfs, b.peak_dbfs),
            ("Brilho (0 a 1)", a.brightness, b.brightness),
        ] {
            println!("{name:<22} {:>10} {:>10} {:>10}", fmt(l), fmt(r), fmt(l.zip(r).map(|(x, y)| y - x)));
        }
        if let Some(value) = cosine {
            println!("WeSpeaker · cosseno {value:.3} (−1 a 1, sem porcentagem de identidade)");
        }
        if let Some(warning) = reason {
            println!("{warning}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: CompareArgs,
    }

    #[test]
    fn aceita_pares_video_e_fala_sem_misturar_as_origens() {
        assert!(Cli::try_parse_from(["dub", "a.wav", "b.wav", "--json"]).is_ok());
        assert!(Cli::try_parse_from(["dub", "video.mp4", "--embedded"]).is_ok());
        assert!(Cli::try_parse_from(["dub", "--project", "p", "--line", "7", "--voices"]).is_ok());
        assert!(Cli::try_parse_from(["dub", "--project", "p"]).is_err());
        assert!(Cli::try_parse_from(["dub", "--project", "p", "--characters", "--json"]).is_ok());
        assert!(Cli::try_parse_from(["dub", "--project", "p", "--characters", "--line", "7"]).is_err());
        assert!(Cli::try_parse_from(["dub", "--characters"]).is_err());
        assert!(Cli::try_parse_from(["dub", "--project", "p", "--wave", "o.html"]).is_ok());
        assert!(Cli::try_parse_from(["dub", "--project", "p", "--wave", "o.html", "--line", "3"]).is_err());
        assert!(Cli::try_parse_from(["dub", "--wave", "o.html"]).is_err());
        assert!(Cli::try_parse_from(["dub", "a.wav"]).is_err());
        assert!(Cli::try_parse_from(["dub", "--project", "p", "--line", "7", "--start", "1"]).is_err());
    }
}
