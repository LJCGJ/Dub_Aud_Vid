//! Nota de semelhança por personagem: quão perto a voz dublada ficou da
//! original, numa escala medida no próprio vídeo.
//!
//! Uma fala de poucos segundos dá uma impressão de voz instável; por isso a
//! nota junta todas as falas confirmadas do personagem. O número cru (cosseno
//! entre as impressões de voz) não diz nada sozinho, então vem com duas
//! referências: o **teto** (a voz original comparada com ela mesma, metade das
//! falas contra a outra metade) e o **piso** (a voz original comparada com a
//! dos outros personagens do vídeo). A proximidade é onde a dublagem cai entre
//! o piso e o teto.
use crate::Project;
use anyhow::Result;
use serde::Serialize;
use std::path::Path;

/// Voz mínima, somando as falas, para a impressão de voz valer como medida.
pub const MIN_SECS: f64 = 4.0;
/// Trilha só com a voz dublada, publicada junto com o projeto a cada (re)dublagem.
pub const DUBBED_VOICE_FILE: &str = dub_core::pipeline::VOICE_TRACK;

/// Janela da fala dublada na trilha: do início da fala até onde o áudio
/// encaixado termina, sem entrar na fala seguinte (a trilha já vem mixada, e
/// uma fala que transborda divide o fim com a próxima). Projetos antigos não
/// guardam o fim: vale o da fala original.
pub fn dub_window(start: f64, end: f64, dub_end: Option<f64>, next_start: Option<f64>) -> (f64, f64) {
    let stop = dub_end.unwrap_or(end);
    (start, next_start.map_or(stop, |n| stop.min(n.max(start))))
}

#[derive(Clone, Debug, Serialize)]
pub struct CharacterScore {
    pub character_id: String,
    pub name: String,
    pub voice_id: String,
    /// Falas usadas e quantas o personagem tem.
    pub lines: usize,
    pub total_lines: usize,
    /// Segundos de voz original usados.
    pub seconds: f64,
    /// Cosseno original × dublagem (−1 a 1).
    pub similarity: Option<f32>,
    /// Original × original (metades das falas): o máximo alcançável aqui.
    pub ceiling: Option<f32>,
    /// Original × outros personagens do vídeo; `None` quando não há outro.
    pub floor: Option<f32>,
    /// Posição da dublagem entre o piso e o teto, de 0 a 1.
    pub closeness: Option<f32>,
    /// Por que alguma medida ficou vazia.
    pub note: Option<String>,
}

/// Piso usado quando o vídeo não tem outro personagem para comparar: vozes de
/// pessoas diferentes ficam perto de zero nesta medida.
pub const DEFAULT_FLOOR: f32 = 0.0;

/// Onde `similarity` cai entre `floor` e `ceiling`, de 0 a 1. Sem teto medido,
/// ou com teto colado no piso, não há escala.
pub fn closeness(similarity: f32, floor: f32, ceiling: f32) -> Option<f32> {
    let span = ceiling - floor;
    (span > 0.05).then(|| ((similarity - floor) / span).clamp(0.0, 1.0))
}

/// Divide as falas em duas metades de duração parecida (para o teto).
pub fn halves(durations: &[f64]) -> (Vec<usize>, Vec<usize>) {
    let mut order: Vec<usize> = (0..durations.len()).collect();
    order.sort_by(|&a, &b| durations[b].total_cmp(&durations[a]));
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let (mut l, mut r) = (0.0, 0.0);
    for i in order {
        if l <= r {
            left.push(i);
            l += durations[i];
        } else {
            right.push(i);
            r += durations[i];
        }
    }
    (left, right)
}

#[cfg(not(feature = "native"))]
pub fn characters(_: &Path) -> Result<Vec<CharacterScore>> {
    anyhow::bail!("A nota de semelhança exige o Dub com engines nativas.")
}

#[cfg(feature = "native")]
pub fn characters(dir: &Path) -> Result<Vec<CharacterScore>> {
    use anyhow::{ensure, Context};
    use dub_core::AudioBuffer;
    use dub_native::{speaker::DEFAULT_MODEL, SpeakerDiarizer};

    crate::storage::ready(dir)?;
    let p = Project::load(dir)?;
    ensure!(
        p.meta.separated,
        "Este projeto foi dublado sem separar a voz do fundo: a música entraria na medida. Use um nível que separe a voz (Médio ou acima)."
    );
    ensure!(
        !p.has_pending(),
        "Há alterações ainda não redubladas: a trilha medida não é a do cadastro atual. Reduble e meça de novo."
    );
    ensure!(
        SpeakerDiarizer::model_available(DEFAULT_MODEL),
        "Instale wespeaker_en_voxceleb_resnet34 (dub models download) para medir a semelhança das vozes."
    );
    let source = if p.meta.voice_path.is_absolute() { p.meta.voice_path.clone() } else { dir.join(&p.meta.voice_path) };
    let original = AudioBuffer::read_wav(&source).context("voz original do projeto")?.resampled(16_000);
    let dubbed_path = dir.join(DUBBED_VOICE_FILE);
    ensure!(dubbed_path.is_file(), "O projeto não tem a trilha da voz dublada. Reduble uma vez para criá-la.");
    let dubbed = AudioBuffer::read_wav(&dubbed_path).context("voz dublada do projeto")?.resampled(16_000);
    let engine = SpeakerDiarizer::load(DEFAULT_MODEL, dub_core::Device::Cpu, 2)?;
    let embed = |samples: &[f32]| -> Option<Vec<f32>> {
        (samples.len() as f64 / 16_000.0 >= MIN_SECS).then(|| engine.embed(samples).ok().flatten()).flatten()
    };
    let cosine = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>().clamp(-1.0, 1.0);

    // Recortes de cada personagem: (original, dublado) por fala elegível.
    struct Pool {
        original: Vec<Vec<f32>>,
        dubbed: Vec<f32>,
        total: usize,
    }
    // Inícios de todas as falas dubladas, em ordem: limite de cada janela.
    let mut starts: Vec<f64> = p.lines.iter().filter(|l| !l.segment.is_singing()).map(|l| l.segment.start).collect();
    starts.sort_by(f64::total_cmp);
    let pools: Vec<Pool> = p
        .characters
        .iter()
        .map(|c| {
            let mut pool = Pool { original: Vec::new(), dubbed: Vec::new(), total: 0 };
            for line in p.lines.iter().filter(|l| l.character_id.as_ref() == Some(&c.character_id)) {
                pool.total += 1;
                let s = &line.segment;
                if line.needs_review() || s.is_singing() || s.overlapped || s.duration() < 0.4 {
                    continue;
                }
                // A referência original não depende do que a dublagem produziu:
                // o teto e o piso ficam iguais entre uma tentativa de voz e outra.
                let mut a = original.slice_seconds(s.start, s.end);
                a.trim_silence(0.003, 0.02);
                if a.rms() < 0.001 {
                    continue;
                }
                pool.original.push(a.samples);
                let next = starts.iter().copied().find(|&t| t > s.start);
                let (from, to) = dub_window(s.start, s.end, line.dub_end, next);
                let mut b = dubbed.slice_seconds(from, to);
                b.trim_silence(0.003, 0.02);
                if b.rms() >= 0.001 {
                    pool.dubbed.extend(b.samples);
                }
            }
            pool
        })
        .collect();
    let all: Vec<Option<Vec<f32>>> = pools.iter().map(|pool| embed(&pool.original.concat())).collect();

    let mut scores = Vec::new();
    for (i, (c, pool)) in p.characters.iter().zip(&pools).enumerate() {
        let seconds = pool.original.iter().map(|x| x.len()).sum::<usize>() as f64 / 16_000.0;
        let mut score = CharacterScore {
            character_id: c.character_id.clone(),
            name: c.name.clone(),
            voice_id: c.voice_id.clone().unwrap_or_else(|| "automática".into()),
            lines: pool.original.len(),
            total_lines: pool.total,
            seconds,
            similarity: None,
            ceiling: None,
            floor: None,
            closeness: None,
            note: None,
        };
        let (Some(own), Some(dub)) = (&all[i], embed(&pool.dubbed)) else {
            score.note = Some(format!("pouca voz confirmada para medir (menos de {MIN_SECS:.0} s)"));
            scores.push(score);
            continue;
        };
        let similarity = cosine(own, &dub);
        score.similarity = Some(similarity);
        let durations: Vec<f64> = pool.original.iter().map(|x| x.len() as f64).collect();
        let (left, right) = halves(&durations);
        let join = |ids: &[usize]| ids.iter().flat_map(|&k| pool.original[k].iter().copied()).collect::<Vec<f32>>();
        score.ceiling = embed(&join(&left)).zip(embed(&join(&right))).map(|(x, y)| cosine(&x, &y));
        let others: Vec<f32> =
            all.iter().enumerate().filter(|(k, _)| *k != i).filter_map(|(_, e)| e.as_ref().map(|e| cosine(own, e))).collect();
        score.floor = (!others.is_empty()).then(|| others.iter().sum::<f32>() / others.len() as f32);
        match score.ceiling {
            Some(ceiling) => score.closeness = closeness(similarity, score.floor.unwrap_or(DEFAULT_FLOOR), ceiling),
            None => score.note = Some("pouca voz para medir o teto (a original contra ela mesma)".into()),
        }
        scores.push(score);
    }
    Ok(scores)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proximidade_fica_entre_o_piso_e_o_teto() {
        assert_eq!(closeness(0.0, 0.0, 0.96), Some(0.0));
        assert!((closeness(0.48, 0.0, 0.96).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(closeness(0.99, 0.0, 0.96), Some(1.0));
        assert_eq!(closeness(-0.2, 0.1, 0.9), Some(0.0));
        // Teto colado no piso: não há escala para dizer nada.
        assert_eq!(closeness(0.5, 0.6, 0.62), None);
    }

    #[test]
    fn a_janela_dublada_segue_o_encaixe_sem_invadir_a_proxima_fala() {
        // Projeto antigo: sem o fim registrado, vale a fala original.
        assert_eq!(dub_window(1.0, 3.0, None, Some(5.0)), (1.0, 3.0));
        // Transbordou até 3.6 e a próxima só começa em 5.0: mede até 3.6.
        assert_eq!(dub_window(1.0, 3.0, Some(3.6), Some(5.0)), (1.0, 3.6));
        // Transbordou por cima da próxima fala: para onde ela começa.
        assert_eq!(dub_window(1.0, 3.0, Some(3.6), Some(3.2)), (1.0, 3.2));
        // Fala curta que terminou antes do fim da janela original.
        assert_eq!(dub_window(1.0, 3.0, Some(2.2), None), (1.0, 2.2));
    }

    #[test]
    fn as_metades_tem_duracao_parecida_e_usam_todas_as_falas() {
        let d = [5.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let (a, b) = halves(&d);
        let sum = |ids: &[usize]| ids.iter().map(|&i| d[i]).sum::<f64>();
        assert_eq!(a.len() + b.len(), d.len());
        assert!((sum(&a) - sum(&b)).abs() <= 1.0);
        let (a, b) = halves(&[3.0]);
        assert_eq!((a.len(), b.len()), (1, 0));
    }
}
