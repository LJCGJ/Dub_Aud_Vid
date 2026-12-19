//! Comparação sob demanda. Não grava áudio nem vetores de locutor no projeto.
use anyhow::Result;
use std::path::Path;

/// PCM s16le mono devolvido por Ffmpeg::comparison_pcm.
pub fn mono(bytes: &[u8]) -> dub_core::AudioBuffer {
    let samples = bytes.as_chunks::<2>().0.iter().map(|v| i16::from_le_bytes(*v) as f32 / 32768.0).collect();
    dub_core::AudioBuffer::new(48_000, samples)
}

#[cfg(not(feature = "native"))]
pub fn voices(_: &Path, _: &Path, _: u8, _: f64, _: f64) -> Result<Vec<u8>> {
    anyhow::bail!("A separação de vozes exige o Dub com engines nativas. Escolha Mixagem completa.")
}

#[cfg(any(feature = "native", test))]
fn channels(pcm: &[u8]) -> [Vec<f32>; 2] {
    let mut mix = [Vec::with_capacity(pcm.len() / 4), Vec::with_capacity(pcm.len() / 4)];
    for sample in pcm.as_chunks::<4>().0 {
        mix[0].push(i16::from_le_bytes([sample[0], sample[1]]) as f32 / 32768.0);
        mix[1].push(i16::from_le_bytes([sample[2], sample[3]]) as f32 / 32768.0);
    }
    mix
}

// Cabeçalho little-endian: estado u32 e cosseno f32. Depois A e B mono em
// 48 kHz, f32, de mesmo comprimento. Estados diferentes de zero não têm nota.
pub fn packet(status: u32, score: f32, a: &[f32], b: &[f32]) -> Vec<u8> {
    let len = a.len().min(b.len());
    let mut bytes = Vec::with_capacity(8 + 8 * len);
    bytes.extend(status.to_le_bytes());
    bytes.extend(score.to_le_bytes());
    for x in a[..len].iter().chain(&b[..len]) {
        bytes.extend(x.to_le_bytes());
    }
    bytes
}

#[cfg(feature = "native")]
fn speaker_score(a: &dub_core::AudioBuffer, b: &dub_core::AudioBuffer) -> Result<(u32, f32)> {
    use dub_native::{speaker::DEFAULT_MODEL, SpeakerDiarizer};
    let prepare = |clip: &dub_core::AudioBuffer| {
        let mut speech = clip.resampled(16_000);
        speech.trim_silence(0.003, 0.02);
        speech
    };
    let (a, b) = (prepare(a), prepare(b));
    if a.duration().min(b.duration()) < 0.4 || a.rms().min(b.rms()) < 0.001 {
        return Ok((1, 0.0));
    }
    if !SpeakerDiarizer::model_available(DEFAULT_MODEL) {
        return Ok((2, 0.0));
    }
    let engine = SpeakerDiarizer::load(DEFAULT_MODEL, dub_core::Device::Cpu, 2)?;
    if let (Some(x), Some(y)) = (engine.embed(&a.samples)?, engine.embed(&b.samples)?) {
        // embed já normaliza os vetores. Limiares de diarização não valem para dublagem.
        let score = x.iter().zip(&y).map(|(u, v)| u * v).sum::<f32>();
        if x.len() == y.len() && !x.is_empty() && score.is_finite() {
            return Ok((0, score.clamp(-1.0, 1.0)));
        }
    }
    Ok((1, 0.0))
}

#[cfg(feature = "native")]
pub fn voices(original: &Path, dubbed: &Path, track: u8, start: f64, duration: f64) -> Result<Vec<u8>> {
    use crate::engines::DEFAULT_SEPARATOR_MODEL;
    use anyhow::Context;
    use dub_core::{AudioBuffer, Device};
    use dub_native::MdxSeparator;

    if !MdxSeparator::model_available(DEFAULT_SEPARATOR_MODEL) {
        anyhow::bail!("Instale Kim_Vocal_2 na aba Modelos ou escolha Mixagem completa.");
    }
    let ff = dub_media::Ffmpeg::locate()?;
    let left = ff.comparison_stereo(original, track, start, duration).context("Original")?;
    let right = ff.comparison_stereo(dubbed, 0, start, duration).context("Dublado")?;
    let common = left.len().min(right.len());
    anyhow::ensure!(common >= 4, "As faixas não têm áudio em comum neste intervalo.");
    let mdx = MdxSeparator::load(DEFAULT_SEPARATOR_MODEL, Device::Cpu, 2).context("Falha ao abrir Kim_Vocal_2")?;
    let isolate = |pcm: &[u8]| -> Result<AudioBuffer> {
        let [l, r] = mdx.separate_stereo(&channels(&pcm[..common]), &|_, _| {})?;
        let samples = l.iter().zip(&r).map(|(x, y)| (x + y) * 0.5).collect();
        Ok(AudioBuffer::new(44_100, samples))
    };
    let a = isolate(&left).context("Separação do original")?;
    let b = isolate(&right).context("Separação da dublagem")?;
    drop(mdx);
    let (status, score) = speaker_score(&a, &b).unwrap_or_else(|e| {
        tracing::warn!("Falha ao comparar as vozes: {e}");
        (3, 0.0)
    });
    Ok(packet(status, score, &a.resampled(48_000).samples, &b.resampled(48_000).samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserva_canais_e_intervalo_comum() {
        let stereo = channels(&[0, 64, 0, 192, 0, 0, 0, 128]);
        assert_eq!(stereo, [vec![0.5, 0.0], vec![-0.5, -1.0]]);
        let bytes = packet(0, -0.25, &stereo[0], &stereo[1][..1]);
        assert_eq!(bytes.len(), 16);
        assert_eq!(bytes[4..8], (-0.25_f32).to_le_bytes());
        assert_eq!(bytes[8..12], 0.5_f32.to_le_bytes());
        assert_eq!(bytes[12..], (-0.5_f32).to_le_bytes());
    }
}
