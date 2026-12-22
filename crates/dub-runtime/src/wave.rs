//! Ondas da voz do ator e da dublagem, lado a lado no tempo.
//!
//! É o desenho de risquinhos das mensagens de voz: risco alto é som forte,
//! linha reta é silêncio. Com a voz original em cima e a dublada embaixo, dá
//! para ver onde a dublagem começa antes do ator, continua depois de ele
//! parar ou fica muda enquanto ele fala — sem depender de uma nota.
use crate::{scoring::DUBBED_VOICE_FILE, Project};
use anyhow::{ensure, Context, Result};
use dub_core::AudioBuffer;
use serde::Serialize;
use std::path::Path;

/// Um risco a cada 40 ms.
pub const STEP: f64 = 0.04;
/// Acima disso (com o trecho mais forte valendo 1) conta como alguém falando.
pub const ACTIVE: f32 = 0.08;
/// Desencaixes mais curtos que isso são respiração e consoantes, não erro.
pub const MIN_MISMATCH: f64 = 0.16;

#[derive(Clone, Debug, Serialize)]
pub struct WaveLine {
    pub segment_id: String,
    pub character: String,
    pub start: f64,
    pub end: f64,
    /// Onde a fala dublada termina de verdade (pode passar de `end`).
    pub dub_end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Wave {
    pub title: String,
    pub seconds: f64,
    pub step: f64,
    /// Altura de cada risco, de 0 a 255.
    pub original: Vec<u8>,
    pub dubbed: Vec<u8>,
    /// Trechos em que só um dos dois fala: (início, fim, quem fala).
    pub mismatches: Vec<(f64, f64, &'static str)>,
    /// Soma dos trechos acima, em segundos, e do tempo em que os dois falam.
    pub mismatch_seconds: f64,
    pub both_seconds: f64,
    pub lines: Vec<WaveLine>,
}

/// Força de cada risco (RMS), com o trecho mais forte valendo 1.
pub fn envelope(audio: &AudioBuffer, step: f64) -> Vec<f32> {
    let n = ((audio.sample_rate as f64 * step) as usize).max(1);
    let mut e: Vec<f32> =
        audio.samples.chunks(n).map(|x| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()).collect();
    let mut sorted = e.clone();
    sorted.sort_by(f32::total_cmp);
    // 99,5%: um estalo isolado não achata o resto.
    let top = sorted.get((sorted.len() as f32 * 0.995) as usize).copied().unwrap_or(0.0).max(1e-4);
    e.iter_mut().for_each(|v| *v = (*v / top).min(1.0));
    e
}

/// Trechos em que só um dos dois passa de [`ACTIVE`], com pelo menos
/// [`MIN_MISMATCH`] de duração.
pub fn mismatches(original: &[f32], dubbed: &[f32], step: f64) -> Vec<(f64, f64, &'static str)> {
    let n = original.len().min(dubbed.len());
    // Blocos crus, risco a risco.
    let mut raw: Vec<(usize, usize, &'static str)> = Vec::new();
    for i in 0..n {
        let who = match (original[i] > ACTIVE, dubbed[i] > ACTIVE) {
            (true, false) => "ator",
            (false, true) => "dublagem",
            _ => continue,
        };
        match raw.last_mut() {
            // Um ou dois riscos de intervalo (uma consoante, um respiro) não
            // partem o mesmo desencaixe em pedaços.
            Some((_, end, w)) if *w == who && i - *end <= 2 => *end = i + 1,
            _ => raw.push((i, i + 1, who)),
        }
    }
    raw.into_iter()
        .filter(|(s, e, _)| (e - s) as f64 * step >= MIN_MISMATCH - 1e-9)
        .map(|(s, e, w)| (s as f64 * step, e as f64 * step, w))
        .collect()
}

pub fn wave(dir: &Path) -> Result<Wave> {
    crate::storage::ready(dir)?;
    let p = Project::load(dir)?;
    let source = if p.meta.voice_path.is_absolute() { p.meta.voice_path.clone() } else { dir.join(&p.meta.voice_path) };
    let original = AudioBuffer::read_wav(&source).context("voz original do projeto")?;
    let dubbed_path = dir.join(DUBBED_VOICE_FILE);
    ensure!(dubbed_path.is_file(), "O projeto não tem a trilha da voz dublada. Reduble uma vez para criá-la.");
    let dubbed = AudioBuffer::read_wav(&dubbed_path).context("voz dublada do projeto")?;
    let (mut a, mut b) = (envelope(&original, STEP), envelope(&dubbed, STEP));
    let n = a.len().max(b.len());
    a.resize(n, 0.0);
    b.resize(n, 0.0);
    let found = mismatches(&a, &b, STEP);
    let both = a.iter().zip(&b).filter(|(x, y)| **x > ACTIVE && **y > ACTIVE).count() as f64 * STEP;
    let name = |id: &Option<String>| {
        id.as_ref().and_then(|id| p.characters.iter().find(|c| &c.character_id == id)).map(|c| c.name.clone()).unwrap_or_default()
    };
    let byte = |v: &[f32]| v.iter().map(|x| (x * 255.0).round() as u8).collect();
    Ok(Wave {
        title: p.meta.title.clone(),
        seconds: n as f64 * STEP,
        step: STEP,
        original: byte(&a),
        dubbed: byte(&b),
        mismatch_seconds: found.iter().map(|(s, e, _)| e - s).sum(),
        both_seconds: both,
        mismatches: found,
        lines: p
            .lines
            .iter()
            .map(|l| WaveLine {
                segment_id: l.segment_id.clone(),
                character: name(&l.character_id),
                start: l.segment.start,
                end: l.segment.end,
                dub_end: l.dub_end.unwrap_or(l.segment.end),
                text: l.segment.target_text.clone().unwrap_or_default(),
            })
            .collect(),
    })
}

/// Página única, que abre sem internet, com as duas ondas e as falas.
pub fn html(w: &Wave) -> Result<String> {
    let data = serde_json::to_string(w)?.replace("</", "<\\/");
    // O desenho é o mesmo arquivo que o aplicativo usa na tela do projeto.
    Ok(PAGE.replace("__SCRIPT__", VIEW).replace("__DATA__", &data))
}

const PAGE: &str = include_str!("wave.html");
const VIEW: &str = include_str!("../../../app/ui/wave.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_envelope_vale_um_no_trecho_mais_forte_e_zero_no_silencio() {
        let sr = 16_000;
        let mut s = vec![0.0f32; sr * 2];
        for (i, v) in s.iter_mut().enumerate().take(sr).skip(sr / 2) {
            *v = if i % 2 == 0 { 0.4 } else { -0.4 };
        }
        let e = envelope(&AudioBuffer::new(sr as u32, s), STEP);
        assert_eq!(e.len(), 50);
        assert!(e[..12].iter().all(|v| *v == 0.0));
        assert!(e[13..25].iter().all(|v| (*v - 1.0).abs() < 1e-3));
        assert!(e[26..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn so_um_falando_vira_desencaixe_e_respiracao_nao() {
        // 25 riscos por segundo. Ator: 1,0–3,0 s. Dublagem: 1,4–3,6 s, com um
        // furo de um risco (40 ms) no meio.
        let n = 125;
        let on = |from: f64, to: f64| -> Vec<f32> {
            (0..n).map(|i| if (from..to).contains(&(i as f64 * STEP)) { 0.9 } else { 0.0 }).collect()
        };
        let actor = on(1.0, 3.0);
        let mut dub = on(1.4, 3.6);
        dub[50] = 0.0; // 2,00 s
        let m = mismatches(&actor, &dub, STEP);
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(m[0].2, "ator");
        assert!((m[0].0 - 1.0).abs() < 1e-6 && (m[0].1 - 1.4).abs() < 1e-6, "{m:?}");
        assert_eq!(m[1].2, "dublagem");
        assert!((m[1].0 - 3.0).abs() < 1e-6 && (m[1].1 - 3.6).abs() < 1e-6, "{m:?}");
        // O ator fala de 1,0 a 2,0 s com a dublagem calada e um respiro de
        // 80 ms no meio: é um desencaixe só, não dois.
        let mut breathy = on(1.0, 2.0);
        breathy[37] = 0.0;
        breathy[38] = 0.0;
        let m = mismatches(&breathy, &vec![0.0; n], STEP);
        assert_eq!(m.len(), 1, "{m:?}");
        assert!((m[0].1 - m[0].0 - 1.0).abs() < 1e-6, "{m:?}");
    }

    #[test]
    fn a_pagina_leva_os_dados_e_nao_quebra_com_texto_do_usuario() {
        let w = Wave {
            title: "Cena </script><b>".into(),
            seconds: 0.08,
            step: STEP,
            original: vec![0, 255],
            dubbed: vec![10, 0],
            mismatches: vec![],
            mismatch_seconds: 0.0,
            both_seconds: 0.0,
            lines: vec![],
        };
        let page = html(&w).unwrap();
        assert!(page.contains("\"original\":[0,255]"));
        assert!(!page.contains("</script><b>"));
        assert!(!page.contains("__DATA__") && !page.contains("__SCRIPT__"));
        assert!(page.contains("function waveView("));
    }
}
