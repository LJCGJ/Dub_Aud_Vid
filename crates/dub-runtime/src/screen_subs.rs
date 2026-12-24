//! Lê a legenda que o vídeo mostra na tela e devolve as falas.
//!
//! Junta as três peças: o ffmpeg entrega a faixa de baixo de cada quadro, o
//! leitor de `dub-native` lê as linhas dos quadros em que a tinta mudou e
//! `dub_core::screen_subs` transforma as leituras em falas.

use dub_core::screen_subs::{consolidate, FrameRead, ScreenLine};
use dub_core::{DubError, Result};
use dub_media::ffmpeg::Region;
use dub_media::Ffmpeg;
use dub_native::screen_text::{ink_signature, same_ink, Rgb, TextReader, BAND_HEIGHT, DEFAULT_MODEL};
use std::path::Path;

/// Quadros lidos por segundo. Uma fala curta fica na tela 0,8 s ou mais:
/// com 2,5 por segundo ela aparece em pelo menos dois quadros.
pub const FPS: f64 = 2.5;

/// Onde a legenda fica quando não se sabe: no centro, perto da borda de
/// baixo. É a posição medida no gameplay de GTA 6; outros jogos podem pôr a
/// legenda em outro lugar.
pub const BOTTOM_BAND: Region = Region { x: 0.10, y: 0.835, w: 0.80, h: 0.14 };

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub region: Region,
    /// Início do trecho, em segundos.
    pub start: f64,
    /// Duração do trecho; `None` vai até o fim.
    pub duration: Option<f64>,
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { region: BOTTOM_BAND, start: 0.0, duration: None, threads: 2 }
    }
}

/// O que a leitura custou, para mostrar ao usuário.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub frames: usize,
    /// Quadros em que a tinta mudou e o leitor rodou.
    pub frames_read: usize,
}

pub fn model_available() -> bool {
    TextReader::model_available(DEFAULT_MODEL)
}

/// Largura da faixa na altura do leitor, par (o ffmpeg exige).
fn band_width(video: (u32, u32), region: Region) -> usize {
    let (w, h) = (f64::from(video.0) * region.w, f64::from(video.1) * region.h);
    let scaled = (w * BAND_HEIGHT as f64 / h.max(1.0)).round() as usize;
    (scaled.max(16) + 1) & !1
}

/// Lê a legenda da tela de `video`. Os horários das falas contam a partir
/// do começo do vídeo, mesmo lendo só um trecho. `on_progress` recebe os
/// segundos de vídeo já lidos.
pub fn read(ff: &Ffmpeg, video: &Path, opts: Options, mut on_progress: impl FnMut(f64)) -> Result<(Vec<ScreenLine>, Stats)> {
    let size = ff
        .probe(video)?
        .video_size
        .ok_or_else(|| DubError::Media("Este arquivo não tem imagem: não há legenda de tela para ler.".into()))?;
    let reader = TextReader::load(DEFAULT_MODEL, opts.threads)?;
    let width = band_width(size, opts.region);
    let mut frames: Vec<FrameRead> = Vec::new();
    let mut stats = Stats::default();
    let mut last: Option<(Vec<u16>, Vec<dub_core::screen_subs::LineRead>)> = None;
    stats.frames = ff.region_frames(video, opts.region, width, BAND_HEIGHT, FPS, opts.start, opts.duration, |n, bytes| {
        let band = Rgb::new(width, BAND_HEIGHT, bytes.to_vec())?;
        let sig = ink_signature(&band);
        let lines = match &last {
            // Mesma tinta do quadro anterior: a leitura também é a mesma.
            Some((s, lines)) if same_ink(s, &sig) => lines.clone(),
            _ => {
                stats.frames_read += 1;
                let lines = reader.read_band(&band)?;
                last = Some((sig, lines.clone()));
                lines
            }
        };
        let time = opts.start + n as f64 / FPS;
        frames.push(FrameRead { time, lines });
        if n % 25 == 0 {
            on_progress(time - opts.start);
        }
        Ok(true)
    })?;
    Ok((consolidate(&frames, 1.0 / FPS), stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn largura_da_faixa_e_par_e_proporcional() {
        // 1920x1080, faixa de 80% x 14%: 1536 x 151,2 px → 224 de altura.
        let w = band_width((1920, 1080), BOTTOM_BAND);
        assert_eq!(w % 2, 0);
        assert!((2270..=2280).contains(&w), "{w}");
        assert_eq!(band_width((1280, 720), BOTTOM_BAND), w);
    }
}
