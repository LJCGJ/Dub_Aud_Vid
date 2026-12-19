//! A prévia e a aplicação usam o mesmo projeto e o mesmo TTS anterior aos efeitos.
use crate::Project;
use anyhow::{ensure, Context, Result};
use dub_core::pipeline::{voice_fit, VoiceTuning};
use dub_core::AudioBuffer;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub character: String,
    pub revision: String,
    /// None restaura o encaixe automático do Dub.
    pub profile: Option<VoiceTuning>,
}

#[derive(Serialize)]
pub struct Preview {
    pub change: Change,
    pub name: String,
    pub current: Option<VoiceTuning>,
    pub used: usize,
    pub total: usize,
    pub separated: bool,
    pub original_hz: Option<f32>,
    pub synthetic_hz: Option<f32>,
}

fn revision(p: &Project) -> Result<String> {
    Ok(dub_core::paths::stable_hash(&serde_json::to_vec(&(&p.characters, &p.lines, &p.meta))?))
}

fn median(mut values: Vec<f32>) -> Option<f32> {
    values.retain(|x| x.is_finite());
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied()
}

// Fração aproximada de energia abaixo de 250 Hz após eliminar o infragrave.
fn bass(mut a: AudioBuffer) -> f32 {
    a.highpass(40.0);
    let rms = a.rms().max(1e-6);
    a.highpass(250.0);
    (1.0 - (a.rms() / rms).powi(2)).clamp(0.01, 1.0)
}

pub fn preview(dir: &Path, character: &str, reset: bool) -> Result<Preview> {
    let p = Project::load(dir)?;
    let c = &p.characters[p.find_character(character)?];
    let lines: Vec<_> = p.lines.iter().filter(|l| l.character_id.as_ref() == Some(&c.character_id)).collect();
    let mut result = Preview {
        change: Change { character: c.character_id.clone(), revision: revision(&p)?, profile: None },
        name: c.name.clone(),
        current: c.tuning,
        total: lines.len(),
        used: 0,
        separated: p.meta.separated,
        original_hz: None,
        synthetic_hz: None,
    };
    if reset {
        ensure!(c.tuning.is_some(), "Este personagem já usa o ajuste automático.");
        return Ok(result);
    }
    ensure!(!p.lines.iter().any(|l| l.pending_audio), "Reduble as edições pendentes antes de medir.");
    let ff = dub_media::Ffmpeg::locate()?;
    let source = if p.meta.voice_path.is_absolute() { p.meta.voice_path.clone() } else { dir.join(&p.meta.voice_path) };
    let mut targets = Vec::new();
    let mut dubbed = Vec::new();
    let mut levels = Vec::new();
    let mut speeds = Vec::new();
    for line in lines {
        let seg = &line.segment;
        if line.needs_review() || seg.is_singing() || seg.overlapped || !(0.4..=15.0).contains(&seg.duration()) {
            continue;
        }
        let Some(key) = seg.audio_hash.as_ref().filter(|k| k.len() == 16 && k.bytes().all(|b| b.is_ascii_hexdigit())) else {
            continue;
        };
        let path = p.audio_cache().join(format!("{key}.wav"));
        if !path.is_file() {
            continue;
        }
        let synth = AudioBuffer::read_wav(&path)?.resampled(16_000);
        let pcm = ff.comparison_pcm(&source, 0, seg.start, seg.duration()).context("ler voz original do projeto")?;
        let original = crate::comparison::mono(&pcm).resampled(16_000);
        if original.rms().min(synth.rms()) < 0.005 {
            continue;
        }
        let (Some(a), Some(b)) = (original.median_f0(), synth.median_f0()) else { continue };
        targets.push((Some(a), original.brightness()));
        dubbed.push((Some(b), synth.brightness()));
        speeds.push((synth.duration() / seg.duration()) as f32);
        levels.push(5.0 * (bass(original) / bass(synth)).log10());
        if targets.len() == 8 {
            break;
        }
    }
    ensure!(!targets.is_empty(), "Sem fala confirmada e audível com cache. Confira o personagem e reduble antes de medir.");
    let fit = voice_fit(&targets, &dubbed);
    result.used = targets.len();
    result.original_hz = median(targets.iter().filter_map(|t| t.0).collect());
    result.synthetic_hz = median(dubbed.iter().filter_map(|t| t.0).collect());
    result.change.profile = Some(VoiceTuning {
        semitones: (12.0 * fit.pitch.log2()).clamp(-4.0, 4.0),
        tilt: fit.tilt,
        bass_db: median(levels).unwrap_or(0.0).clamp(-3.0, 3.0),
        speed: (1.0 + (median(speeds).unwrap_or(1.0) - 1.0) * 0.25).clamp(0.95, 1.05),
    });
    Ok(result)
}

/// Só altera o projeto em memória. run_redub grava o perfil depois da exportação.
pub(crate) fn apply(p: &mut Project, change: &Change) -> Result<PathBuf> {
    ensure!(revision(p)? == change.revision, "O projeto mudou. Gere outra prévia.");
    ensure!(change.profile.is_none_or(VoiceTuning::valid), "Ajuste vocal fora dos limites.");
    let index = p.find_character(&change.character)?;
    p.characters[index].tuning = change.profile;
    let old = p.meta.output.as_ref().context("O projeto ainda não tem saída.")?;
    let stem = old.file_stem().context("Nome de saída inválido")?.to_string_lossy();
    let stem: &str = stem.rsplit_once(".ajuste-")
        .filter(|(_, suffix)| suffix.parse::<u32>().is_ok())
        .map_or(stem.as_ref(), |(base, _)| base);
    let ext = old.extension().context("Saída sem extensão")?.to_string_lossy();
    for n in 1..=9999 {
        let path = old.with_file_name(format!("{stem}.ajuste-{n}.{ext}"));
        if !path.try_exists()? {
            return Ok(path);
        }
    }
    anyhow::bail!("Não foi possível escolher um nome livre para a nova saída.")
}
