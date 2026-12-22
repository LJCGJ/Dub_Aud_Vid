//! Diarização nativa: quem fala em cada trecho, sem Python.
//!
//! Cada trecho da voz isolada vira um vetor ("impressão de voz") com o modelo
//! WeSpeaker ResNet34 (ONNX, 26 MB) e os vetores são agrupados por
//! semelhança. Trechos do mesmo personagem ficam no mesmo grupo e recebem a
//! mesma voz na dublagem.
//!
//! Medido em três vozes reais (dois narradores e um personagem de jogo com
//! trilha por baixo): dentro da mesma voz a semelhança mediana ficou entre
//! 0,58 e 0,80; entre vozes diferentes, no máximo 0,40. O limiar de 0,35 na
//! ligação média separou as três sem erro.
//!
//! Depois do agrupamento vem a **decisão** ([`decide`]): cada fala é comparada
//! com a voz média de cada personagem e sai como confirmada, incerta ou
//! desconhecida. Uma fala duvidosa nunca cria um personagem (e, com ele, uma
//! voz nova na dublagem); fica com o mais parecido e é listada para revisão.
//!
//! Limites calibrados nas mesmas três vozes (51 falas), comparando cada fala
//! com a voz média do falante sem contar a própria fala: do mesmo falante,
//! entre 0,63 e 0,94; de outro falante, entre -0,03 e 0,38. `CONFIRM` (0,50)
//! fica no meio dessa folga. São poucas vozes e nenhuma cena com vários
//! personagens: os limites devem ser revistos com mais gravações.

use crate::piper::{effective_device, ort_err, OrtEngine};
use dub_core::engines::{Diarizer, Engine, EngineInfo};
use dub_core::paths::{self, ModelKind};
use dub_core::{AudioBuffer, Device, DubError, Result, Segment, Speaker, SpeakerStatus};
use ort::value::Tensor;
use realfft::RealFftPlanner;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::{info, warn};

pub const DEFAULT_MODEL: &str = "wespeaker_en_voxceleb_resnet34";
const SR: u32 = 16_000;
const N_MEL: usize = 80;
const FRAME: usize = 400; // 25 ms
const SHIFT: usize = 160; // 10 ms
const N_FFT: usize = 512;
/// Semelhança média mínima para dois grupos serem a mesma voz.
const SAME_SPEAKER: f32 = 0.35;
/// Semelhança mínima com a voz média do personagem para confirmar a fala.
pub const CONFIRM: f32 = 0.50;
/// Abaixo disso a fala não se parece com nenhum personagem.
pub const REJECT: f32 = 0.40;
/// Folga mínima entre o personagem mais parecido e o segundo.
pub const MARGIN: f32 = 0.15;
/// Um grupo só vira personagem com pelo menos duas falas ou este tempo de fala.
pub const MIN_EVIDENCE_SECS: f64 = 4.0;
/// Abaixo disso, com qualquer personagem, a fala é de uma voz nova. Medido
/// em 40 locutores reais (LibriSpeech dev-clean): uma fala de 1 s ou mais
/// da mesma pessoa fica abaixo de 0,25 em 1 a 2% dos casos (0,5% a partir
/// de 1,3 s); a de outra pessoa do mesmo sexo, em 85%.
pub const NEW_VOICE: f32 = 0.25;
/// O mesmo para falas de 0,8 a 1 s, que medem pior: nelas a mesma pessoa
/// fica abaixo de 0,20 em cerca de 2% dos casos. Abaixo de 0,8 s a medida
/// não separa (5% já com 0,25) e a fala nunca vira personagem.
pub const NEW_VOICE_SHORT: f32 = 0.20;
const NEW_VOICE_MIN_SECS: f64 = 0.8;
/// Fala que começa até este tempo depois (ou antes) de outra do mesmo
/// personagem está colada nela e nunca troca de voz.
pub const GLUED_SECS: f64 = 2.0;
/// Duração mínima de um trecho para entrar no agrupamento.
const MIN_SECS: f64 = 1.0;
/// Duração mínima para ao menos comparar o trecho com os personagens.
const MIN_COMPARE_SECS: f64 = 0.4;

pub struct SpeakerDiarizer {
    engine: OrtEngine,
    name: String,
    mel: Vec<Vec<(usize, f32)>>,
    window: Vec<f32>,
    found: Mutex<Vec<Speaker>>,
}

impl SpeakerDiarizer {
    pub fn load(model: &str, device: Device, threads: usize) -> Result<Self> {
        let path = resolve_model(model)?;
        // O grafo é pequeno e os trechos são curtos: CPU dá conta e evita
        // disputar memória com a síntese em GPU integrada.
        let device = match effective_device(device) {
            Device::DirectMl => Device::Cpu,
            d => d,
        };
        info!(model = %path.display(), %device, "carregando modelo de falantes");
        let engine = OrtEngine::open("wespeaker", &path, device, threads)?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| model.to_string());
        Ok(Self { engine, name, mel: mel_filters(), window: povey_window(), found: Mutex::new(Vec::new()) })
    }

    pub fn model_available(model: &str) -> bool {
        resolve_model(model).is_ok()
    }

    /// Impressão de voz (vetor normalizado) de um trecho mono a 16 kHz.
    pub fn embed(&self, samples: &[f32]) -> Result<Option<Vec<f32>>> {
        let feats = self.fbank(samples);
        let t = feats.len() / N_MEL;
        if t < 30 {
            return Ok(None);
        }
        let emb: Vec<f32> = self.engine.run(|session| {
            let input = Tensor::from_array(([1usize, t, N_MEL], feats.clone())).map_err(ort_err)?;
            let outputs = session.run(ort::inputs!["feats" => input]).map_err(ort_err)?;
            let (_shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(ort_err)?;
            Ok(data.to_vec())
        })?;
        let norm = emb.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm <= 1e-6 {
            return Ok(None);
        }
        Ok(Some(emb.iter().map(|v| v / norm).collect()))
    }

    /// Fbank no padrão Kaldi (o que o WeSpeaker espera): amostras na escala
    /// int16, pré-ênfase 0,97, janela Povey, 80 filtros mel de 20 Hz a Nyquist,
    /// log e média removida por coeficiente. Saída `[T * 80]`.
    fn fbank(&self, samples: &[f32]) -> Vec<f32> {
        if samples.len() < FRAME {
            return Vec::new();
        }
        let n = 1 + (samples.len() - FRAME) / SHIFT;
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(N_FFT);
        let mut buf = vec![0.0f32; N_FFT];
        let mut spec = fft.make_output_vec();
        let mut out = vec![0.0f32; n * N_MEL];
        for f in 0..n {
            let x = &samples[f * SHIFT..f * SHIFT + FRAME];
            let mean = x.iter().sum::<f32>() / FRAME as f32;
            buf.iter_mut().for_each(|v| *v = 0.0);
            let mut prev = (x[0] - mean) * 32768.0;
            buf[0] = prev * (1.0 - 0.97) * self.window[0];
            for k in 1..FRAME {
                let cur = (x[k] - mean) * 32768.0;
                buf[k] = (cur - 0.97 * prev) * self.window[k];
                prev = cur;
            }
            fft.process(&mut buf, &mut spec).expect("fft");
            for (m, filt) in self.mel.iter().enumerate() {
                let e: f32 = filt.iter().map(|(bin, w)| spec[*bin].norm_sqr() * w).sum();
                out[f * N_MEL + m] = e.max(f32::EPSILON).ln();
            }
        }
        for m in 0..N_MEL {
            let mean = (0..n).map(|f| out[f * N_MEL + m]).sum::<f32>() / n as f32;
            for f in 0..n {
                out[f * N_MEL + m] -= mean;
            }
        }
        out
    }
}

fn povey_window() -> Vec<f32> {
    (0..FRAME).map(|i| (0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FRAME - 1) as f32).cos()).powf(0.85)).collect()
}

fn mel_filters() -> Vec<Vec<(usize, f32)>> {
    let mel = |f: f32| 1127.0 * (1.0 + f / 700.0).ln();
    let (lo, hi) = (mel(20.0), mel(SR as f32 / 2.0));
    let pts: Vec<f32> = (0..N_MEL + 2).map(|i| lo + (hi - lo) * i as f32 / (N_MEL + 1) as f32).collect();
    let bins = N_FFT / 2 + 1;
    (0..N_MEL)
        .map(|m| {
            let (l, c, r) = (pts[m], pts[m + 1], pts[m + 2]);
            (0..bins)
                .filter_map(|b| {
                    let fm = mel(b as f32 * SR as f32 / N_FFT as f32);
                    let w = ((fm - l) / (c - l)).min((r - fm) / (r - c));
                    (w > 0.0).then_some((b, w))
                })
                .collect()
        })
        .collect()
}

fn resolve_model(model: &str) -> Result<PathBuf> {
    let p = Path::new(model);
    if p.extension().is_some() && p.is_file() {
        return Ok(p.to_path_buf());
    }
    paths::find(ModelKind::Speaker, &format!("{model}.onnx")).ok_or_else(|| DubError::EngineUnavailable {
        engine: "wespeaker".into(),
        reason: format!(
            "modelo de falantes '{model}' não encontrado em {:?} (rode: dub models download {model})",
            paths::model_dirs(ModelKind::Speaker)
        ),
    })
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Agrupamento aglomerativo por ligação média: junta os dois grupos mais
/// parecidos enquanto a semelhança média entre eles for ao menos `threshold`.
/// Devolve o grupo de cada vetor, numerados pela ordem de aparição.
pub fn cluster(embeddings: &[Vec<f32>], threshold: f32) -> Vec<usize> {
    let n = embeddings.len();
    let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    let sim: Vec<Vec<f32>> = embeddings.iter().map(|a| embeddings.iter().map(|b| cosine(a, b)).collect()).collect();
    loop {
        let mut best: Option<(f32, usize, usize)> = None;
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let mut total = 0.0f32;
                for a in &groups[i] {
                    for b in &groups[j] {
                        total += sim[*a][*b];
                    }
                }
                let avg = total / (groups[i].len() * groups[j].len()) as f32;
                if best.map(|b| avg > b.0).unwrap_or(true) {
                    best = Some((avg, i, j));
                }
            }
        }
        match best {
            Some((avg, i, j)) if avg >= threshold => {
                let moved = groups.remove(j);
                groups[i].extend(moved);
            }
            _ => break,
        }
    }
    groups.sort_by_key(|g| g.iter().copied().min().unwrap_or(0));
    let mut label = vec![0usize; n];
    for (k, g) in groups.iter().enumerate() {
        for i in g {
            label[*i] = k;
        }
    }
    label
}

/// Resultado da decisão para uma fala.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeakerDecision {
    /// Personagem atribuído (índice por ordem de aparição).
    pub speaker: usize,
    /// Semelhança com a voz média desse personagem.
    pub similarity: f32,
    /// Folga em relação ao segundo personagem mais parecido (1.0 se só há um).
    pub margin: f32,
    pub status: SpeakerStatus,
}

/// Onde a fala está no vídeo: é o que impede a voz de mudar no meio de uma
/// fala do mesmo personagem.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineContext {
    pub start: f64,
    pub end: f64,
    /// Índice da fala cuja frase esta continua (a anterior terminou sem
    /// ponto), se houver.
    pub continues: Option<usize>,
}

fn centroid(embeddings: &[Vec<f32>], members: &[usize], skip: Option<usize>) -> Option<Vec<f32>> {
    let dim = embeddings.first()?.len();
    let mut c = vec![0f32; dim];
    let mut n = 0;
    for m in members {
        if Some(*m) == skip {
            continue;
        }
        for (a, b) in c.iter_mut().zip(&embeddings[*m]) {
            *a += b;
        }
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let norm = c.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    c.iter_mut().for_each(|v| *v /= norm);
    Some(c)
}

/// Camada de decisão entre o reconhecimento e a escolha da voz.
///
/// `clusterable[i]` diz se a fala `i` é longa o bastante para ajudar a
/// formar personagens; as demais só são comparadas com os já formados.
/// Devolve o número de personagens e a decisão de cada fala.
///
/// Regras:
/// - um grupo só vira personagem com evidência (duas falas ou
///   [`MIN_EVIDENCE_SECS`]); um grito ou sussurro isolado, que o agrupamento
///   separaria, não ganha voz própria;
/// - a fala é `Confirmed` quando se parece com um personagem
///   ([`CONFIRM`]) e está longe dos outros ([`MARGIN`]); `Unknown` quando
///   não se parece com ninguém ([`REJECT`]); `Uncertain` no meio;
/// - na dúvida a fala fica com o personagem mais parecido — a dúvida não
///   troca a voz para um personagem novo;
/// - a fala que continua a frase da anterior fica com o personagem dela;
/// - uma fala só vira personagem novo quando não se parece com ninguém
///   ([`NEW_VOICE`]), tem duração para medir e não está colada
///   ([`GLUED_SECS`]) em outra fala do personagem com que ficaria. Ela
///   continua marcada `Unknown`, para aparecer na revisão.
pub fn decide(
    embeddings: &[Vec<f32>],
    durations: &[f64],
    clusterable: &[bool],
    context: &[LineContext],
) -> (usize, Vec<SpeakerDecision>) {
    let n = embeddings.len();
    if n == 0 {
        return (0, Vec::new());
    }
    let pool: Vec<usize> = (0..n).filter(|i| clusterable[*i]).collect();
    let pool = if pool.is_empty() { (0..n).collect() } else { pool };
    let pool_embs: Vec<Vec<f32>> = pool.iter().map(|i| embeddings[*i].clone()).collect();
    let labels = cluster(&pool_embs, SAME_SPEAKER);
    let n_groups = labels.iter().copied().max().unwrap_or(0) + 1;
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); n_groups];
    for (k, l) in pool.iter().zip(&labels) {
        groups[*l].push(*k);
    }
    let secs = |g: &Vec<usize>| g.iter().map(|i| durations[*i]).sum::<f64>();
    let mut cast: Vec<Vec<usize>> = groups.iter().filter(|g| g.len() >= 2 || secs(g) >= MIN_EVIDENCE_SECS).cloned().collect();
    if cast.is_empty() {
        // Nenhum grupo com evidência: fica o que mais falou.
        let best = groups.iter().max_by(|a, b| secs(a).partial_cmp(&secs(b)).unwrap()).cloned().unwrap_or_default();
        cast.push(best);
    }
    let mut decisions: Vec<SpeakerDecision> = (0..n)
        .map(|i| {
            let mut sims: Vec<(f32, usize)> = cast
                .iter()
                .enumerate()
                .filter_map(|(k, members)| {
                    // Sem contar a própria fala, para ela não se confirmar sozinha.
                    let c = centroid(embeddings, members, Some(i)).or_else(|| centroid(embeddings, members, None))?;
                    Some((cosine(&embeddings[i], &c), k))
                })
                .collect();
            sims.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            let (similarity, speaker) = sims[0];
            let margin = sims.get(1).map(|s| similarity - s.0).unwrap_or(1.0);
            // Personagem de uma fala só: ela é a própria referência.
            let alone = cast[speaker].len() == 1 && cast[speaker][0] == i;
            let status = if alone || (similarity >= CONFIRM && margin >= MARGIN) {
                SpeakerStatus::Confirmed
            } else if similarity < REJECT {
                SpeakerStatus::Unknown
            } else {
                SpeakerStatus::Uncertain
            };
            SpeakerDecision { speaker, similarity, margin, status }
        })
        .collect();

    // Vozes novas. Só entram onde não há como ser "o mesmo personagem
    // mudando de voz no meio da fala": longe das outras falas dele e fora
    // de uma frase em andamento.
    //
    // Primeiro quem tem a voz diferente; depois sai quem está colada numa
    // fala que é mesmo do personagem. Duas falas seguidas de uma pessoa nova
    // ficam provisoriamente com o mesmo personagem antigo: se uma contasse
    // como "fala dele" para a outra, as duas se seguravam e nenhuma virava
    // personagem.
    let different: Vec<bool> = (0..n)
        .map(|i| {
            decisions[i].status == SpeakerStatus::Unknown
                && durations[i] >= NEW_VOICE_MIN_SECS
                && decisions[i].similarity < if durations[i] >= MIN_SECS { NEW_VOICE } else { NEW_VOICE_SHORT }
                && context[i].continues.is_none()
                && !(cast[decisions[i].speaker].len() == 1 && cast[decisions[i].speaker][0] == i)
        })
        .collect();
    let glued = |i: usize| {
        (0..n).any(|j| {
            j != i
                && !different[j]
                && decisions[j].speaker == decisions[i].speaker
                && (context[i].start - context[j].end).max(context[j].start - context[i].end) < GLUED_SECS
        })
    };
    let fresh: Vec<usize> = (0..n).filter(|&i| different[i] && !glued(i)).collect();
    let mut total = cast.len();
    if !fresh.is_empty() {
        let fresh_embs: Vec<Vec<f32>> = fresh.iter().map(|i| embeddings[*i].clone()).collect();
        let labels = cluster(&fresh_embs, SAME_SPEAKER);
        for (i, l) in fresh.iter().zip(&labels) {
            decisions[*i].speaker = cast.len() + l;
        }
        total += labels.iter().copied().max().unwrap_or(0) + 1;
    }
    // Frase em andamento: a continuação fala com a voz de quem a começou.
    for i in 0..n {
        if let Some(p) = context[i].continues.filter(|p| *p < n && *p != i) {
            if decisions[i].status != SpeakerStatus::Confirmed && decisions[i].speaker != decisions[p].speaker {
                decisions[i].speaker = decisions[p].speaker;
            }
        }
    }
    (total, decisions)
}

impl Engine for SpeakerDiarizer {
    fn info(&self) -> EngineInfo {
        EngineInfo { name: "wespeaker".into(), model: self.name.clone(), device: self.engine.device().to_string() }
    }
}

impl Diarizer for SpeakerDiarizer {
    fn diarize(&self, audio: &Path, mut segments: Vec<Segment>) -> Result<Vec<Segment>> {
        let voice = AudioBuffer::read_wav(audio)?.resampled(SR);
        // Impressão de voz de cada trecho com duração suficiente para medir.
        let mut idx: Vec<usize> = Vec::new();
        let mut embs: Vec<Vec<f32>> = Vec::new();
        for (i, s) in segments.iter().enumerate() {
            if s.duration() < MIN_COMPARE_SECS {
                continue;
            }
            let piece = voice.slice_seconds(s.start, s.end);
            if let Some(e) = self.embed(&piece.samples)? {
                idx.push(i);
                embs.push(e);
            }
        }
        if embs.is_empty() {
            return Ok(segments);
        }
        let durations: Vec<f64> = idx.iter().map(|i| segments[*i].duration()).collect();
        let clusterable: Vec<bool> = durations.iter().map(|d| *d >= MIN_SECS).collect();
        // Fala que continua uma frase aberta da anterior (sem ponto no fim e
        // sem pausa longa entre as duas).
        let closes = |t: &str| matches!(t.trim_end().chars().last(), Some('.' | '!' | '?' | '…'));
        let context: Vec<LineContext> = idx
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let continues = (k > 0)
                    .then(|| idx[k - 1])
                    .filter(|&p| p + 1 == i && !closes(&segments[p].source_text) && segments[i].start - segments[p].end < 12.0)
                    .map(|_| k - 1);
                LineContext { start: segments[i].start, end: segments[i].end, continues }
            })
            .collect();
        let (n_speakers, decisions) = decide(&embs, &durations, &clusterable, &context);
        let name = |k: usize| Speaker(format!("falante-{}", k + 1));
        let mut assigned: Vec<Option<usize>> = vec![None; segments.len()];
        for (i, d) in idx.iter().zip(&decisions) {
            assigned[*i] = Some(d.speaker);
            segments[*i].speaker_status = Some(d.status);
            segments[*i].speaker_similarity = Some(d.similarity);
            if d.status != SpeakerStatus::Confirmed {
                warn!(
                    inicio = %format!("{:.1}", segments[*i].start),
                    falante = %name(d.speaker).0,
                    semelhanca = %format!("{:.2}", d.similarity),
                    folga = %format!("{:.2}", d.margin),
                    estado = ?d.status,
                    "fala sem certeza do falante"
                );
            }
        }
        // Trechos curtos demais para medir: sem evidência acústica, ficam com
        // o falante vizinho mais próximo no tempo e marcados como desconhecidos.
        let measured = assigned.clone();
        for i in 0..segments.len() {
            if measured[i].is_some() {
                continue;
            }
            let prev = (0..i).rev().find(|k| measured[*k].is_some());
            let next = (i + 1..segments.len()).find(|k| measured[*k].is_some());
            assigned[i] = match (prev, next) {
                (Some(p), Some(n)) => {
                    let dp = segments[i].start - segments[p].end;
                    let dn = segments[n].start - segments[i].end;
                    measured[if dp <= dn { p } else { n }]
                }
                (Some(p), None) => measured[p],
                (None, Some(n)) => measured[n],
                (None, None) => Some(0),
            };
            // Com um personagem só não há o que errar.
            segments[i].speaker_status = Some(if n_speakers <= 1 { SpeakerStatus::Confirmed } else { SpeakerStatus::Unknown });
        }
        for (s, a) in segments.iter_mut().zip(&assigned) {
            s.speaker = a.map(name);
        }
        // Gênero pelo timbre: a impressão de voz do falante inteiro (média das
        // falas medidas, pesada pela duração) projetada no eixo masculino–feminino.
        for k in 0..n_speakers {
            let mut pooled = vec![0.0f32; embs[0].len()];
            for ((e, d), dur) in embs.iter().zip(&decisions).zip(&durations) {
                if d.speaker == k {
                    pooled.iter_mut().zip(e).for_each(|(p, x)| *p += x * *dur as f32);
                }
            }
            let Some(score) = crate::gender_axis::score(&pooled) else { continue };
            if score.abs() < crate::gender_axis::MARGIN {
                warn!(falante = %name(k).0, leitura = %format!("{score:+.2}"), "gênero do falante incerto pelo timbre: confira a voz escolhida");
            }
            for (s, a) in segments.iter_mut().zip(&assigned) {
                if *a == Some(k) {
                    s.voice_gender = Some(score);
                }
            }
        }
        let count = |st: SpeakerStatus| segments.iter().filter(|s| s.speaker_status == Some(st)).count();
        info!(
            falantes = n_speakers,
            trechos = segments.len(),
            confirmados = count(SpeakerStatus::Confirmed),
            incertos = count(SpeakerStatus::Uncertain),
            desconhecidos = count(SpeakerStatus::Unknown),
            "falantes identificados"
        );
        if let Ok(mut f) = self.found.lock() {
            *f = (0..n_speakers).map(name).collect();
        }
        Ok(segments)
    }

    fn speakers(&self) -> Vec<Speaker> {
        self.found.lock().map(|f| f.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clusters_similar_vectors() {
        let a = vec![1.0, 0.0, 0.0];
        let a2 = vec![0.95, 0.31, 0.0];
        let b = vec![0.0, 1.0, 0.0];
        let b2 = vec![0.1, 0.99, 0.0];
        let labels = cluster(&[a, b.clone(), a2, b2, b], 0.35);
        assert_eq!(labels, vec![0, 1, 0, 1, 1]);
        // Tudo parecido: um grupo só.
        let one = cluster(&[vec![1.0, 0.0], vec![0.9, 0.44], vec![0.8, 0.6]], 0.35);
        assert!(one.iter().all(|l| *l == 0));
    }

    /// Falas bem separadas no tempo (30 s entre uma e outra).
    fn apart(n: usize) -> Vec<LineContext> {
        (0..n).map(|i| LineContext { start: i as f64 * 30.0, end: i as f64 * 30.0 + 3.0, continues: None }).collect()
    }

    fn unit(v: &[f32]) -> Vec<f32> {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    #[test]
    fn a_shout_from_a_known_speaker_does_not_become_a_new_character() {
        // A fala três vezes; a quarta é um grito: semelhança ~0,45 com A,
        // abaixo do limiar de agrupamento com cada fala isolada.
        let a = [unit(&[1.0, 0.05, 0.0, 0.0]), unit(&[1.0, 0.0, 0.05, 0.0]), unit(&[1.0, -0.05, 0.0, 0.0])];
        let shout = unit(&[0.45, 0.0, 0.0, 0.89]);
        let embs = vec![a[0].clone(), a[1].clone(), shout, a[2].clone()];
        let (n, d) = decide(&embs, &[3.0, 3.0, 1.2, 3.0], &[true; 4], &apart(4));
        assert_eq!(n, 1, "o grito não pode virar personagem");
        assert_eq!(d[2].speaker, 0);
        assert_eq!(d[2].status, SpeakerStatus::Uncertain);
        assert!([0, 1, 3].iter().all(|i| d[*i].status == SpeakerStatus::Confirmed));
    }

    #[test]
    fn a_line_between_two_characters_is_uncertain_and_keeps_the_cast() {
        let a = [unit(&[1.0, 0.0, 0.05]), unit(&[1.0, 0.0, -0.05])];
        let b = [unit(&[0.0, 1.0, 0.05]), unit(&[0.0, 1.0, -0.05])];
        let between = unit(&[0.72, 0.69, 0.0]);
        let embs = vec![a[0].clone(), b[0].clone(), between, a[1].clone(), b[1].clone()];
        let (n, d) = decide(&embs, &[3.0, 3.0, 0.8, 3.0, 3.0], &[true, true, false, true, true], &apart(5));
        assert_eq!(n, 2);
        assert_eq!(d[2].status, SpeakerStatus::Uncertain);
        assert!(d[2].margin < MARGIN);
        assert_eq!((d[0].speaker, d[1].speaker, d[3].speaker, d[4].speaker), (0, 1, 0, 1));
        assert!([0, 1, 3, 4].iter().all(|i| d[*i].status == SpeakerStatus::Confirmed));
    }

    #[test]
    fn uma_voz_nova_so_entra_longe_das_falas_do_personagem() {
        let a = [unit(&[1.0, 0.05, 0.0]), unit(&[1.0, -0.05, 0.0])];
        let c = unit(&[0.1, 0.0, 1.0]);
        let embs = [a[0].clone(), c.clone(), a[1].clone()];
        // Colada na fala de A (0,5 s depois): pode ser A gritando. Fica com A.
        let glued = [
            LineContext { start: 0.0, end: 3.0, continues: None },
            LineContext { start: 3.5, end: 5.0, continues: None },
            LineContext { start: 40.0, end: 43.0, continues: None },
        ];
        let (n, d) = decide(&embs, &[3.0, 1.5, 3.0], &[true; 3], &glued);
        assert_eq!(n, 1);
        assert_eq!((d[1].speaker, d[1].status), (0, SpeakerStatus::Unknown));
        // Longe das falas de A e sem se parecer com ninguém: é outra pessoa.
        // Continua marcada para revisão.
        let (n, d) = decide(&embs, &[3.0, 1.5, 3.0], &[true; 3], &apart(3));
        assert_eq!(n, 2);
        assert_eq!((d[1].speaker, d[1].status), (1, SpeakerStatus::Unknown));
        assert_eq!((d[0].speaker, d[2].speaker), (0, 0));
        // Curta demais para medir: não vira personagem.
        let (n, _) = decide(&embs, &[3.0, 0.7, 3.0], &[true, false, true], &apart(3));
        assert_eq!(n, 1);
        // De 0,8 a 1 s o limite é mais apertado: 0,10 passa, 0,22 não.
        let (n, _) = decide(&embs, &[3.0, 0.9, 3.0], &[true, false, true], &apart(3));
        assert_eq!(n, 2);
        let quase = unit(&[0.22, 0.0, 0.975]);
        let (n, _) = decide(&[a[0].clone(), quase.clone(), a[1].clone()], &[3.0, 0.9, 3.0], &[true, false, true], &apart(3));
        assert_eq!(n, 1);
        let (n, _) = decide(&[a[0].clone(), quase, a[1].clone()], &[3.0, 1.5, 3.0], &[true; 3], &apart(3));
        assert_eq!(n, 2);
        // Parecida "mais ou menos" (0,33) com A: dúvida não cria personagem.
        let meio = unit(&[0.35, 0.0, 0.94]);
        let (n, d) = decide(&[a[0].clone(), meio, a[1].clone()], &[3.0, 1.5, 3.0], &[true; 3], &apart(3));
        assert_eq!(n, 1);
        assert_eq!(d[1].speaker, 0);
        // Duas falas novas parecidas entre si viram um personagem só, confirmado
        // pelo agrupamento (duas falas são evidência).
        let c2 = unit(&[0.0, 0.1, 1.0]);
        let (n, d) = decide(&[a[0].clone(), c, a[1].clone(), c2], &[3.0, 1.5, 3.0, 1.5], &[true; 4], &apart(4));
        assert_eq!(n, 2);
        assert!(d.iter().all(|x| x.status == SpeakerStatus::Confirmed));
    }

    #[test]
    fn duas_falas_seguidas_de_uma_pessoa_nova_nao_se_seguram() {
        let a = [unit(&[1.0, 0.05, 0.0]), unit(&[1.0, -0.05, 0.0])];
        // Duas falas de uma voz nova, parecidas entre si mas abaixo do
        // limite de "mesma pessoa" do agrupamento, 0,5 s uma da outra e
        // longe das falas de A.
        let c1 = unit(&[0.1, 0.0, 1.0]);
        let c2 = unit(&[0.0, 0.95, 0.31]);
        let embs = [a[0].clone(), a[1].clone(), c1, c2];
        let ctx = [
            LineContext { start: 0.0, end: 3.0, continues: None },
            LineContext { start: 4.0, end: 7.0, continues: None },
            LineContext { start: 60.0, end: 61.2, continues: None },
            LineContext { start: 61.7, end: 62.9, continues: None },
        ];
        let (n, d) = decide(&embs, &[3.0, 3.0, 1.2, 1.2], &[true, true, false, false], &ctx);
        assert!(n >= 2, "as duas ficaram presas ao personagem antigo: {d:?}");
        assert!(d[2].speaker != 0 && d[3].speaker != 0, "{d:?}");
        // Colada numa fala que é mesmo de A, continua com A.
        let near = [ctx[0], ctx[1], LineContext { start: 7.5, end: 8.7, continues: None }, ctx[3]];
        let (_, d) = decide(&embs, &[3.0, 3.0, 1.2, 1.2], &[true, true, false, false], &near);
        assert_eq!(d[2].speaker, 0);
    }

    #[test]
    fn a_continuacao_da_frase_fica_com_quem_a_comecou() {
        let a = [unit(&[1.0, 0.05, 0.0]), unit(&[1.0, -0.05, 0.0])];
        let b = [unit(&[0.0, 1.0, 0.05]), unit(&[0.0, 1.0, -0.05])];
        // A quinta fala continua a frase da quarta (de A), 8 s depois, e não
        // se parece com ninguém: sem a regra viraria um personagem novo.
        let odd = unit(&[0.1, 0.1, 1.0]);
        let embs = vec![a[0].clone(), b[0].clone(), b[1].clone(), a[1].clone(), odd];
        let mut ctx = apart(5);
        ctx[4] = LineContext { start: 101.0, end: 102.2, continues: Some(3) };
        let (n, d) = decide(&embs, &[3.0, 3.0, 3.0, 3.0, 1.2], &[true; 5], &ctx);
        assert_eq!(n, 2);
        assert_eq!(d[4].speaker, d[3].speaker);
        assert_eq!(d[4].status, SpeakerStatus::Unknown);
    }

    #[test]
    fn mel_filters_cover_the_band() {
        let f = mel_filters();
        assert_eq!(f.len(), N_MEL);
        assert!(f.iter().all(|m| !m.is_empty()));
        assert!(f[0][0].0 <= 2 && f[N_MEL - 1].last().unwrap().0 >= 250);
    }
}
