//! Legenda que o próprio vídeo mostra na tela: das leituras quadro a quadro
//! às falas, cada uma com início, fim, texto e quem fala.
//!
//! O leitor (em `dub-native`) entrega, para cada quadro, as linhas de texto
//! que achou. Aqui elas viram falas:
//!
//! - uma linha que começa com `Nome:` abre uma fala e dá o rótulo dela;
//! - a linha clara seguinte, sem rótulo, é a continuação da mesma fala;
//! - uma linha mais apagada, sem rótulo, é a fala de **outra pessoa** ao
//!   mesmo tempo (o jogo a mostra em cinza, embaixo da principal);
//! - a mesma fala vista em quadros seguidos é uma fala só, e o texto que
//!   fica é o mais visto.
//!
//! Medido num gameplay de GTA 6: a cor do rótulo identifica o personagem do
//! começo ao fim, mesmo quando o rótulo é o mesmo ("Stranger:" em verde e em
//! roxo são pessoas diferentes). Por isso a cor acompanha a fala.

use crate::segment::{ScreenCue, Segment, Speaker, SpeakerStatus};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Confiança mínima do leitor para uma linha contar. O que o leitor "lê" no
/// cenário fica abaixo de 0,4; as falas de verdade, acima de 0,85.
pub const MIN_CONFIDENCE: f32 = 0.6;
/// Diferença de claridade (0–255) para uma linha sem rótulo ser a fala
/// apagada de outra pessoa. Medido: texto principal perto de 245, linha
/// cinza perto de 160.
const ASIDE_DIMMER_BY: u8 = 45;
/// Semelhança mínima (0 a 1) para duas leituras serem a mesma fala.
const SAME_LINE: f32 = 0.75;

/// Diferença de matiz (graus) até onde duas leituras são a mesma cor. O
/// matiz é medido em faixas de 12°, e a mesma cor cai em duas vizinhas.
pub const SAME_HUE: u16 = 24;

/// Uma linha lida num quadro.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineRead {
    pub text: String,
    /// Confiança média das letras (0 a 1).
    pub confidence: f32,
    /// Claridade da tinta da linha (0–255).
    pub brightness: u8,
    /// Matiz (0–359) da parte colorida da linha, se houver: a cor do rótulo.
    pub hue: Option<u16>,
}

/// As linhas de um quadro, de cima para baixo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameRead {
    /// Instante do quadro, em segundos.
    pub time: f64,
    pub lines: Vec<LineRead>,
}

/// Uma fala da legenda da tela.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenLine {
    /// Quando a legenda apareceu e sumiu. Não é o horário da voz: a legenda
    /// pode entrar até um segundo antes ou depois da fala.
    pub start: f64,
    pub end: f64,
    /// Nome que o vídeo mostra antes da fala ("Cop", "Jason").
    pub label: Option<String>,
    /// Cor do rótulo (matiz, 0–359).
    pub hue: Option<u16>,
    pub text: String,
    /// Fala apagada, sem rótulo, mostrada junto com a de outra pessoa.
    pub aside: bool,
    pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Caption {
    label: Option<String>,
    hue: Option<u16>,
    text: String,
    aside: bool,
    confidence: f32,
}

/// Separa `Nome: fala`. O nome começa com letra maiúscula e é curto.
pub fn split_label(text: &str) -> (Option<&str>, &str) {
    let Some(pos) = text.find(':') else { return (None, text) };
    let (name, rest) = (text[..pos].trim(), text[pos + 1..].trim_start());
    let ok = (2..=24).contains(&name.chars().count())
        && name.chars().next().is_some_and(char::is_uppercase)
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '\''))
        && name.split_whitespace().count() <= 3
        // "Nome:fala" sem espaço costuma ser hora ou endereço, não rótulo.
        && (text[pos + 1..].starts_with(' ') || text[pos + 1..].is_empty());
    if ok {
        (Some(name), rest)
    } else {
        (None, text)
    }
}

/// As falas mostradas num quadro.
fn captions(lines: &[LineRead]) -> Vec<Caption> {
    let good: Vec<&LineRead> = lines
        .iter()
        .filter(|l| l.confidence >= MIN_CONFIDENCE && l.text.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .collect();
    let brightest = good.iter().map(|l| l.brightness).max().unwrap_or(0);
    let mut out: Vec<Caption> = Vec::new();
    for l in good {
        let (label, text) = split_label(&l.text);
        let dim = brightest.saturating_sub(l.brightness) >= ASIDE_DIMMER_BY;
        if label.is_none() {
            if let Some(last) = out.last_mut() {
                // Continua a fala de cima se as duas forem do mesmo tipo.
                if last.aside == dim {
                    last.text.push(' ');
                    last.text.push_str(text);
                    last.confidence = last.confidence.min(l.confidence);
                    continue;
                }
            }
        }
        if text.is_empty() {
            continue;
        }
        out.push(Caption {
            label: label.map(str::to_string),
            hue: if label.is_some() { l.hue } else { None },
            text: text.to_string(),
            aside: label.is_none() && dim,
            confidence: l.confidence,
        });
    }
    out
}

fn normalized(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Semelhança de 0 a 1 entre dois textos, sem contar pontuação nem caixa.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (normalized(a), normalized(b));
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f32 / longest as f32
}

struct Track {
    start: f64,
    last: f64,
    aside: bool,
    /// (texto, rótulo, vezes visto, soma da confiança)
    seen: Vec<(String, Option<String>, u32, f32)>,
    hues: Vec<u16>,
}

impl Track {
    fn matches(&self, c: &Caption) -> bool {
        self.aside == c.aside && self.seen.iter().any(|(t, ..)| similarity(t, &c.text) >= SAME_LINE)
    }

    fn add(&mut self, c: &Caption, time: f64) {
        self.last = time;
        if let Some(h) = c.hue {
            self.hues.push(h);
        }
        match self.seen.iter_mut().find(|(t, l, ..)| *t == c.text && *l == c.label) {
            Some(s) => {
                s.2 += 1;
                s.3 += c.confidence;
            }
            None => self.seen.push((c.text.clone(), c.label.clone(), 1, c.confidence)),
        }
    }

    fn finish(mut self, step: f64) -> Option<ScreenLine> {
        let frames: u32 = self.seen.iter().map(|s| s.2).sum();
        // O texto mais visto; no empate, o lido com mais confiança.
        let (text, label, n, sum) = self.seen.into_iter().max_by(|a, b| {
            a.2.cmp(&b.2).then((a.3 / a.2 as f32).partial_cmp(&(b.3 / b.2 as f32)).unwrap_or(std::cmp::Ordering::Equal))
        })?;
        let confidence = sum / n as f32;
        // Visto num quadro só, só vale se o leitor tiver muita certeza.
        if frames < 2 && confidence < 0.9 {
            return None;
        }
        self.hues.sort_unstable();
        let hue = self.hues.get(self.hues.len() / 2).copied();
        Some(ScreenLine { start: self.start, end: self.last + step, label, hue, text, aside: self.aside, confidence })
    }
}

/// Junta as leituras em falas. `step` é o intervalo entre quadros, em
/// segundos. Os quadros vêm em ordem de tempo, **todos** (quando o leitor
/// reaproveita a leitura de um quadro igual ao anterior, ela vem repetida).
pub fn consolidate(frames: &[FrameRead], step: f64) -> Vec<ScreenLine> {
    let mut open: Vec<Track> = Vec::new();
    let mut done: Vec<ScreenLine> = Vec::new();
    for f in frames {
        let caps = captions(&f.lines);
        let mut used = vec![false; open.len()];
        for c in &caps {
            match open.iter().enumerate().position(|(i, t)| !used[i] && t.matches(c)) {
                Some(i) => {
                    open[i].add(c, f.time);
                    used[i] = true;
                }
                None => {
                    let mut t = Track { start: f.time, last: f.time, aside: c.aside, seen: Vec::new(), hues: Vec::new() };
                    t.add(c, f.time);
                    open.push(t);
                    used.push(true);
                }
            }
        }
        // Fecha o que sumiu. Um quadro sem a fala (transição, clarão) não a
        // encerra: ela continua se voltar no quadro seguinte.
        let mut i = 0;
        while i < open.len() {
            if used[i] || f.time - open[i].last < step * 1.5 {
                i += 1;
            } else {
                used.remove(i);
                done.extend(open.remove(i).finish(step));
            }
        }
    }
    done.extend(open.into_iter().filter_map(|t| t.finish(step)));
    done.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.aside.cmp(&b.aside)));
    done
}

/// Uma palavra ouvida pela transcrição, com o horário dela na voz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedWord {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Folga, em segundos, entre a legenda estar na tela e a palavra ser dita.
/// Medido: a legenda entra até cerca de 1 s antes ou depois da voz.
const SCREEN_SLACK: f64 = 2.5;
/// Duas palavras são a mesma a partir desta semelhança ("stole" e "sold"
/// ficam abaixo; "tryin'" e "trying" ficam acima).
const SAME_WORD: f32 = 0.7;

/// Resultado de casar a legenda da tela com a transcrição.
#[derive(Debug, Clone)]
pub struct Reconciled {
    pub segments: Vec<Segment>,
    /// Falas da legenda com pelo menos uma palavra achada na voz.
    pub heard: usize,
    /// Falas da legenda mantidas sem nenhuma palavra achada na voz.
    pub unheard: usize,
    /// Linhas da legenda descartadas: sem rótulo e sem voz (aviso do jogo).
    pub dropped: usize,
    /// Falas só da transcrição, em trechos sem legenda.
    pub voice_only: usize,
    /// Falas em que o texto da legenda difere do que a transcrição ouviu.
    pub corrected: usize,
}

fn word_key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Casa a legenda da tela com a transcrição.
///
/// A legenda manda no **texto** e na divisão das falas; a transcrição dá o
/// **horário**, palavra por palavra. As palavras das duas são alinhadas em
/// ordem, e uma palavra só casa com uma fala que estava na tela perto do
/// instante em que foi dita.
///
/// - Fala da legenda com palavras achadas na voz: começa na primeira e
///   termina na última.
/// - Fala com rótulo (ou apagada) sem nenhuma palavra achada: fica, com o
///   horário da tela, marcada como não ouvida. É fala que a transcrição
///   perdeu.
/// - Linha sem rótulo e sem voz: sai. É aviso do jogo, não fala.
/// - Fala da transcrição onde não havia legenda: fica como estava.
pub fn reconcile(voice: &[Segment], words: &[TimedWord], lines: &[ScreenLine]) -> Reconciled {
    let mut lines: Vec<&ScreenLine> = lines.iter().collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.aside.cmp(&b.aside)));
    // Palavras da legenda, cada uma com a sua fala.
    let tokens: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| l.text.split_whitespace().map(word_key).filter(|k| !k.is_empty()).map(move |k| (i, k)))
        .collect();
    let heard: Vec<(usize, String)> =
        words.iter().enumerate().map(|(i, w)| (i, word_key(&w.text))).filter(|(_, k)| !k.is_empty()).collect();

    // Alinhamento global (Needleman-Wunsch) entre as duas sequências.
    let (n, m) = (heard.len(), tokens.len());
    const GAP: i32 = -1;
    let pair = |hi: usize, ti: usize| -> Option<i32> {
        let w = &words[heard[hi].0];
        let l = lines[tokens[ti].0];
        if w.end < l.start - SCREEN_SLACK || w.start > l.end + SCREEN_SLACK {
            return None;
        }
        let (a, b) = (&heard[hi].1, &tokens[ti].1);
        if a == b {
            Some(3)
        } else if similarity(a, b) >= SAME_WORD {
            Some(2)
        } else {
            // Palavra trocada pela transcrição no meio de uma fala certa.
            Some(-1)
        }
    };
    let width = m + 1;
    let mut score = vec![0i32; (n + 1) * width];
    let mut step = vec![0u8; (n + 1) * width]; // 1 = casa, 2 = pula ouvida, 3 = pula legenda
    for i in 1..=n {
        score[i * width] = i as i32 * GAP;
        step[i * width] = 2;
    }
    for j in 1..=m {
        score[j] = j as i32 * GAP;
        step[j] = 3;
    }
    for i in 1..=n {
        for j in 1..=m {
            let mut best = (score[(i - 1) * width + j] + GAP, 2u8);
            let left = score[i * width + j - 1] + GAP;
            if left > best.0 {
                best = (left, 3);
            }
            if let Some(p) = pair(i - 1, j - 1) {
                let diag = score[(i - 1) * width + j - 1] + p;
                if diag >= best.0 {
                    best = (diag, 1);
                }
            }
            score[i * width + j] = best.0;
            step[i * width + j] = best.1;
        }
    }
    // Volta pelo caminho: para cada fala, as palavras ouvidas que casaram.
    let mut matched: Vec<Vec<usize>> = vec![Vec::new(); lines.len()];
    let mut exact = vec![0usize; lines.len()];
    let mut used = vec![false; words.len()];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        match step[i * width + j] {
            1 => {
                let (wi, li) = (heard[i - 1].0, tokens[j - 1].0);
                if heard[i - 1].1 == tokens[j - 1].1 || similarity(&heard[i - 1].1, &tokens[j - 1].1) >= SAME_WORD {
                    matched[li].push(wi);
                    exact[li] += usize::from(heard[i - 1].1 == tokens[j - 1].1);
                }
                used[wi] = true;
                i -= 1;
                j -= 1;
            }
            2 => i -= 1,
            _ => j -= 1,
        }
    }

    let mut out: Vec<Segment> = Vec::new();
    let mut stats = Reconciled { segments: Vec::new(), heard: 0, unheard: 0, dropped: 0, voice_only: 0, corrected: 0 };
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for (li, l) in lines.iter().enumerate() {
        let total = l.text.split_whitespace().map(word_key).filter(|k| !k.is_empty()).count();
        let found = &matched[li];
        let (start, end, was_heard) = match (found.iter().min(), found.iter().max()) {
            (Some(&a), Some(&b)) => (words[a].start, words[b].end.max(words[a].start + 0.05), true),
            _ if l.label.is_some() || l.aside => (l.start, l.end, false),
            _ => {
                stats.dropped += 1;
                continue;
            }
        };
        if was_heard {
            stats.heard += 1;
            stats.corrected += usize::from(exact[li] < total);
        } else {
            stats.unheard += 1;
        }
        spans.push((start, end));
        let mut s = Segment::new(0, start, end, l.text.clone());
        // A fala principal que dividiu a tela com a fala apagada.
        let beside = l.aside.then(|| {
            let shared = |m: &&&ScreenLine| (l.end.min(m.end) - l.start.max(m.start)).max(0.0);
            lines
                .iter()
                .filter(|m| !m.aside && shared(m) > 0.0)
                .max_by(|a, b| shared(a).total_cmp(&shared(b)))
                .map(|m| (m.label.clone(), m.hue))
        });
        s.screen =
            Some(ScreenCue { label: l.label.clone(), hue: l.hue, aside: l.aside, heard: was_heard, beside: beside.flatten() });
        out.push(s);
    }
    // O que a transcrição ouviu onde não havia legenda nenhuma.
    for v in voice {
        let mine: Vec<usize> =
            (0..words.len()).filter(|&k| words[k].start >= v.start - 0.01 && words[k].end <= v.end + 0.01).collect();
        let free = mine.iter().filter(|&&k| !used[k]).count();
        let mid = (v.start + v.end) / 2.0;
        let covered = spans.iter().any(|(a, b)| mid >= a - 0.5 && mid <= b + 0.5)
            || lines.iter().any(|l| mid >= l.start - 0.5 && mid <= l.end + 0.5);
        // Pedaço repetido de uma fala que a legenda já deu (a transcrição às
        // vezes escreve o começo da frase duas vezes).
        let key = word_key(&v.source_text);
        let echo = !key.is_empty()
            && lines.iter().any(|l| (l.start - v.end).abs() <= 6.0 && key.len() >= 4 && word_key(&l.text).contains(&key));
        if !covered && !echo && (mine.is_empty() || free * 10 >= mine.len() * 6) {
            stats.voice_only += 1;
            out.push(v.clone());
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    for (i, s) in out.iter_mut().enumerate() {
        s.index = i;
    }
    stats.segments = out;
    stats
}

/// O que a legenda resolveu sobre quem fala.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CueStats {
    /// Personagens que a legenda distingue.
    pub characters: usize,
    /// Falas que a voz deixava em dúvida e a legenda confirmou.
    pub resolved: usize,
    /// Falas cujo falante a legenda trocou.
    pub reassigned: usize,
}

fn hue_distance(a: u16, b: u16) -> u16 {
    let d = a.abs_diff(b);
    d.min(360 - d)
}

/// Usa o rótulo e a cor da legenda da tela para decidir quem fala, depois
/// que a identificação pela voz já deu o seu palpite em `speaker`.
///
/// Cada par (rótulo, cor) é um personagem da legenda. Dois pares viram a
/// mesma pessoa quando têm rótulos diferentes, a voz aponta o mesmo falante
/// nos dois e um só aparece depois que o outro some: é o jogo trocando
/// "Stranger" pelo nome. Pares com o mesmo rótulo e cores diferentes nunca
/// se juntam: o jogo está dizendo que são pessoas diferentes.
///
/// As falas com rótulo saem confirmadas, com o falante do seu personagem.
/// Fala apagada (sem rótulo) e fala só da transcrição ficam com o que a voz
/// disse, mas seguem o personagem quando a voz aponta um falante que a
/// legenda ligou a ele.
pub fn apply_cues(segments: &mut [Segment]) -> CueStats {
    // 1. Personagens da legenda: (rótulo, grupo de cor). A cor só separa
    //    pessoas quando o rótulo tem duas cores bem usadas ("Stranger" verde
    //    e roxo). Uma cor rara num rótulo é leitura errada (o cenário atrás
    //    do nome) e vai para a cor principal dele.
    let norm = |l: &str| l.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let mut seen_hues: HashMap<String, Vec<(u16, usize)>> = HashMap::new();
    let mut per_label: HashMap<String, usize> = HashMap::new();
    for s in segments.iter() {
        if let Some(ScreenCue { label: Some(l), hue, .. }) = &s.screen {
            *per_label.entry(norm(l)).or_default() += 1;
            if let Some(h) = hue {
                let list = seen_hues.entry(norm(l)).or_default();
                match list.iter_mut().find(|(x, _)| hue_distance(*x, *h) <= SAME_HUE) {
                    Some(g) => g.1 += 1,
                    None => list.push((*h, 1)),
                }
            }
        }
    }
    let mut hues: HashMap<String, Vec<u16>> = HashMap::new();
    for (label, mut list) in seen_hues {
        let total = per_label.get(&label).copied().unwrap_or(0);
        list.sort_by_key(|(h, n)| (std::cmp::Reverse(*n), *h));
        let main = list[0].0;
        let mut kept: Vec<u16> = list.iter().filter(|(_, n)| *n >= 2 && *n * 5 >= total).map(|(h, _)| *h).collect();
        if kept.is_empty() {
            kept.push(main);
        }
        hues.insert(label, kept);
    }
    let key_of = |s: &Segment| -> Option<(String, usize)> {
        let cue = s.screen.as_ref()?;
        let label = norm(cue.label.as_ref()?);
        let group = match (cue.hue, hues.get(&label)) {
            // Cor rara: fica com a cor principal do rótulo.
            (Some(h), Some(g)) => g.iter().position(|x| hue_distance(*x, h) <= SAME_HUE).unwrap_or(0),
            // Sem cor lida: se o rótulo só tem uma cor, é ela.
            (None, Some(g)) if g.len() == 1 => 0,
            (None, Some(_)) => usize::MAX,
            _ => 0,
        };
        Some((label, group))
    };
    let keys: Vec<Option<(String, usize)>> = segments.iter().map(key_of).collect();
    let mut order: Vec<(String, usize)> = Vec::new();
    for k in keys.iter().flatten() {
        if !order.contains(k) {
            order.push(k.clone());
        }
    }
    if order.is_empty() {
        return CueStats::default();
    }

    // 2. O falante que a voz mais aponta em cada personagem, e quando ele aparece.
    struct Info {
        voice: Option<(Speaker, usize, usize)>, // (falante, votos, total)
        first: f64,
        last: f64,
        display: String,
    }
    let mut info: Vec<Info> = Vec::new();
    for k in &order {
        let mine: Vec<&Segment> = segments.iter().zip(&keys).filter(|(_, kk)| kk.as_ref() == Some(k)).map(|(s, _)| s).collect();
        let sure: Vec<&Segment> = mine.iter().copied().filter(|s| s.speaker_status == Some(SpeakerStatus::Confirmed)).collect();
        let pool = if sure.is_empty() { &mine } else { &sure };
        let mut votes: HashMap<&Speaker, usize> = HashMap::new();
        for s in pool.iter() {
            if let Some(sp) = &s.speaker {
                *votes.entry(sp).or_default() += 1;
            }
        }
        let total: usize = votes.values().sum();
        let voice =
            votes.into_iter().max_by_key(|(sp, n)| (*n, std::cmp::Reverse(sp.0.clone()))).map(|(sp, n)| (sp.clone(), n, total));
        let display = mine.iter().find_map(|s| s.screen.as_ref()?.label.clone()).unwrap_or_else(|| k.0.clone());
        info.push(Info {
            voice,
            first: mine.iter().map(|s| s.start).fold(f64::INFINITY, f64::min),
            last: mine.iter().map(|s| s.end).fold(f64::NEG_INFINITY, f64::max),
            display,
        });
    }

    // 3. Junta o par que é a mesma pessoa com outro nome.
    let mut person: Vec<usize> = (0..order.len()).collect();
    for a in 0..order.len() {
        for b in a + 1..order.len() {
            let (Some((va, na, ta)), Some((vb, nb, tb))) = (&info[a].voice, &info[b].voice) else { continue };
            let strong = |n: &usize, t: &usize| *n >= 2 && *n * 10 >= *t * 6;
            let apart = info[a].last <= info[b].first || info[b].last <= info[a].first;
            if order[a].0 != order[b].0 && va == vb && strong(na, ta) && strong(nb, tb) && apart {
                let (from, to) = (person[b], person[a]);
                for p in person.iter_mut().filter(|p| **p == from) {
                    *p = to;
                }
            }
        }
    }

    // 4. Um falante por pessoa. O nome é o do rótulo que aparece por último
    //    (o nome de verdade vem depois do "Stranger").
    let mut speaker_of: HashMap<usize, Speaker> = HashMap::new();
    let mut voice_to_person: HashMap<Speaker, Option<usize>> = HashMap::new();
    let mut ids: Vec<usize> = person.clone();
    ids.sort_unstable();
    ids.dedup();
    for &id in &ids {
        let members: Vec<usize> = (0..order.len()).filter(|&i| person[i] == id).collect();
        let named = members.iter().copied().max_by(|&x, &y| info[x].first.total_cmp(&info[y].first)).unwrap_or(id);
        let shared = order.iter().enumerate().any(|(i, k)| person[i] != id && k.0 == order[named].0);
        let name = if shared {
            let hue = hues.get(&order[named].0).and_then(|g| g.get(order[named].1)).map(|h| format!(" {h}")).unwrap_or_default();
            format!("{}{hue}", info[named].display)
        } else {
            info[named].display.clone()
        };
        speaker_of.insert(id, Speaker(format!("tela:{name}")));
        for &m in &members {
            if let Some((v, n, t)) = &info[m].voice {
                if *n * 10 >= *t * 6 {
                    // Um falante da voz que serve a duas pessoas não decide nada.
                    voice_to_person
                        .entry(v.clone())
                        .and_modify(|p| {
                            if *p != Some(id) {
                                *p = None
                            }
                        })
                        .or_insert(Some(id));
                }
            }
        }
    }

    // 5. Aplica.
    let mut stats = CueStats { characters: ids.len(), ..CueStats::default() };
    for (s, k) in segments.iter_mut().zip(&keys) {
        match k.as_ref().and_then(|k| order.iter().position(|o| o == k)) {
            Some(i) => {
                let sp = speaker_of[&person[i]].clone();
                let voice_person = s.speaker.as_ref().and_then(|v| voice_to_person.get(v).copied().flatten());
                stats.resolved += usize::from(s.speaker_status != Some(SpeakerStatus::Confirmed));
                stats.reassigned += usize::from(voice_person.is_some_and(|p| p != person[i]));
                s.speaker = Some(sp);
                s.speaker_status = Some(SpeakerStatus::Confirmed);
            }
            None => {
                if let Some(Some(p)) = s.speaker.as_ref().map(|v| voice_to_person.get(v).copied().flatten()) {
                    s.speaker = Some(speaker_of[&p].clone());
                }
            }
        }
    }

    // 6. Fala apagada: o jogo a mostra embaixo da fala de outra pessoa, então
    //    não é dessa pessoa. O palpite é quem conversava com ela: o último
    //    personagem diferente que falou. Fica em dúvida, para o usuário
    //    conferir, mas não cria um personagem (e uma voz) novo.
    let labelled: Vec<(f64, f64, usize)> = segments
        .iter()
        .zip(&keys)
        .filter_map(|(s, k)| Some((s.start, s.end, person[order.iter().position(|o| Some(o) == k.as_ref())?])))
        .collect();
    for s in segments.iter_mut() {
        if !s.screen.as_ref().is_some_and(|c| c.aside) {
            continue;
        }
        let gap = |a: f64, b: f64| {
            if s.end < a {
                a - s.end
            } else if s.start > b {
                s.start - b
            } else {
                0.0
            }
        };
        // A legenda diz com qual fala a apagada dividiu a tela; sem isso,
        // vale a fala rotulada mais próxima no tempo.
        let shown = s.screen.as_ref().and_then(|c| c.beside.as_ref()).and_then(|(label, hue)| {
            let label = norm(label.as_ref()?);
            let group = match (hue, hues.get(&label)) {
                (Some(h), Some(g)) => g.iter().position(|x| hue_distance(*x, *h) <= SAME_HUE).unwrap_or(0),
                _ => 0,
            };
            order.iter().position(|o| *o == (label.clone(), group)).map(|i| person[i])
        });
        let near =
            labelled.iter().filter(|l| gap(l.0, l.1) <= 4.0).min_by(|x, y| gap(x.0, x.1).total_cmp(&gap(y.0, y.1))).map(|l| l.2);
        let Some(with) = shown.or(near) else { continue };
        let other =
            labelled.iter().filter(|l| l.2 != with && l.0 <= s.start && s.start - l.1 <= 30.0).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some(&(_, _, p)) = other {
            s.speaker = Some(speaker_of[&p].clone());
            s.speaker_status = Some(SpeakerStatus::Uncertain);
        }
    }
    stats
}

/// As falas em formato SRT, para conferir a leitura num player.
pub fn to_srt(lines: &[ScreenLine]) -> String {
    let stamp = |t: f64| {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let who = match (&l.label, l.aside) {
            (Some(n), _) => format!("[{n}] "),
            (None, true) => "[outra pessoa] ".to_string(),
            (None, false) => String::new(),
        };
        out.push_str(&format!("{}\n{} --> {}\n{who}{}\n\n", i + 1, stamp(l.start), stamp(l.end), l.text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, brightness: u8, hue: Option<u16>) -> LineRead {
        LineRead { text: text.into(), confidence: 0.94, brightness, hue }
    }

    fn frames(step: f64, shots: &[Vec<LineRead>]) -> Vec<FrameRead> {
        shots.iter().enumerate().map(|(i, l)| FrameRead { time: i as f64 * step, lines: l.clone() }).collect()
    }

    #[test]
    fn rotulo_e_separado_da_fala() {
        assert_eq!(split_label("Stranger: Okay..."), (Some("Stranger"), "Okay..."));
        assert_eq!(split_label("Old Man: Hey."), (Some("Old Man"), "Hey."));
        assert_eq!(split_label("You're in no position."), (None, "You're in no position."));
        assert_eq!(split_label("Meet me at 10:30 tonight"), (None, "Meet me at 10:30 tonight"));
        assert_eq!(split_label("listen: it's fine"), (None, "listen: it's fine"));
    }

    #[test]
    fn linha_clara_continua_e_linha_cinza_e_de_outra_pessoa() {
        let wrap = vec![line("Stranger: Relax, homie.", 245, Some(74)), line("You're in no position to say \"wow\".", 244, None)];
        let two = vec![line("Stranger: I stole it for my mother.", 245, Some(74)), line("Wow.", 160, None)];
        let got = consolidate(&frames(0.4, &[wrap.clone(), wrap, two.clone(), two]), 0.4);
        assert_eq!(got.len(), 3, "{got:#?}");
        assert_eq!(got[0].text, "Relax, homie. You're in no position to say \"wow\".");
        assert_eq!((got[0].label.as_deref(), got[0].hue, got[0].aside), (Some("Stranger"), Some(74), false));
        assert_eq!(got[1].text, "I stole it for my mother.");
        assert_eq!((got[2].text.as_str(), got[2].aside, got[2].label.as_deref()), ("Wow.", true, None));
        assert!((got[2].start - 0.8).abs() < 1e-9 && (got[2].end - 1.6).abs() < 1e-9);
    }

    #[test]
    fn o_texto_mais_visto_vence_a_leitura_torta() {
        let bad = vec![line("Stranger: Okay, pullin here.", 245, Some(300))];
        let good = vec![line("Stranger: Okay, pull in here.", 245, Some(300))];
        let got = consolidate(&frames(0.4, &[bad, good.clone(), good.clone(), good, vec![]]), 0.4);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].text, "Okay, pull in here.");
        assert!((got[0].start - 0.0).abs() < 1e-9 && (got[0].end - 1.6).abs() < 1e-9);
    }

    #[test]
    fn um_quadro_sem_leitura_nao_parte_a_fala() {
        let l = vec![line("Stranger: Why? Crazy?", 245, Some(300))];
        let got = consolidate(&frames(0.4, &[l.clone(), vec![], l.clone(), l, vec![], vec![]]), 0.4);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!((got[0].end - 1.6).abs() < 1e-9);
    }

    #[test]
    fn mesma_palavra_com_cores_diferentes_sao_falas_seguidas() {
        let lucia = vec![line("Stranger: Wow.", 245, Some(74))];
        let jason = vec![line("Stranger: Shut up.", 245, Some(300))];
        let got = consolidate(&frames(0.4, &[lucia.clone(), lucia, jason.clone(), jason]), 0.4);
        assert_eq!(
            got.iter().map(|l| (l.text.as_str(), l.hue)).collect::<Vec<_>>(),
            [("Wow.", Some(74)), ("Shut up.", Some(300))]
        );
    }

    #[test]
    fn lixo_do_cenario_fica_de_fora() {
        let junk = LineRead { text: "GGE9oR RarG".into(), confidence: 0.32, brightness: 200, hue: None };
        // Um quadro só, com confiança média: também não vale.
        let flash = LineRead { text: "prs oSs".into(), confidence: 0.7, brightness: 200, hue: None };
        let got = consolidate(&frames(0.4, &[vec![junk.clone()], vec![junk], vec![], vec![flash], vec![]]), 0.4);
        assert!(got.is_empty(), "{got:#?}");
    }

    #[test]
    fn semelhanca_ignora_pontuacao_e_caixa() {
        assert!((similarity("Okay, pull in here.", "okay pull in here") - 1.0).abs() < 1e-6);
        assert!(similarity("Okay, pullin here.", "Okay, pull in here.") > 0.9);
        assert!(similarity("Wow.", "Shut up.") < 0.3);
    }

    fn words(list: &[(f64, &str)]) -> Vec<TimedWord> {
        list.iter().map(|(t, w)| TimedWord { start: *t, end: *t + 0.2, text: (*w).into() }).collect()
    }

    fn screen(start: f64, end: f64, label: Option<&str>, hue: Option<u16>, text: &str, aside: bool) -> ScreenLine {
        ScreenLine { start, end, label: label.map(str::to_string), hue, text: text.into(), aside, confidence: 0.95 }
    }

    #[test]
    fn a_legenda_da_o_texto_e_a_voz_da_o_horario() {
        // A transcrição emendou duas falas e errou "stole" e o nome.
        let w = words(&[
            (51.0, "you"),
            (51.2, "really"),
            (51.4, "sold"),
            (51.6, "this"),
            (51.8, "for"),
            (52.0, "your"),
            (52.2, "mom"),
            (54.0, "we'll"),
            (54.3, "see"),
            (54.6, "ya"),
        ]);
        let voice = vec![Segment::new(0, 51.0, 54.8, "you really sold this for your mom we'll see ya")];
        let lines = [
            screen(50.4, 52.4, Some("Stranger"), Some(300), "You really stole this for your mom?", false),
            screen(53.6, 55.0, Some("Lucia"), Some(186), "Lucia.", false),
        ];
        let r = reconcile(&voice, &w, &lines);
        assert_eq!(r.segments.len(), 2, "{:#?}", r.segments);
        let a = &r.segments[0];
        assert_eq!(a.source_text, "You really stole this for your mom?");
        assert!((a.start - 51.0).abs() < 1e-9 && (a.end - 52.4).abs() < 1e-9, "{} {}", a.start, a.end);
        assert_eq!(a.screen.as_ref().map(|c| (c.label.as_deref(), c.hue, c.heard)), Some((Some("Stranger"), Some(300), true)));
        // "Lucia." não casou com "we'll see ya": fica, no horário da tela.
        let b = &r.segments[1];
        assert_eq!(b.source_text, "Lucia.");
        assert_eq!(b.screen.as_ref().map(|c| c.heard), Some(false));
        assert!((b.start - 53.6).abs() < 1e-9);
        assert_eq!((r.heard, r.unheard, r.corrected, r.voice_only, r.dropped), (1, 1, 1, 0, 0));
    }

    #[test]
    fn fala_apagada_de_outra_pessoa_ganha_o_proprio_horario() {
        let w =
            words(&[(10.0, "I"), (10.2, "stole"), (10.4, "it"), (10.6, "for"), (10.8, "my"), (11.0, "mother"), (11.6, "wow")]);
        let voice = vec![Segment::new(0, 10.0, 11.8, "I stole it for my mother wow")];
        let lines = [
            screen(9.6, 12.0, Some("Stranger"), Some(66), "I stole it for my mother.", false),
            screen(9.6, 12.0, None, None, "Wow.", true),
        ];
        let r = reconcile(&voice, &w, &lines);
        assert_eq!(r.segments.len(), 2);
        assert_eq!(r.segments[0].source_text, "I stole it for my mother.");
        assert!((r.segments[0].end - 11.2).abs() < 1e-9);
        assert_eq!(r.segments[1].source_text, "Wow.");
        assert!((r.segments[1].start - 11.6).abs() < 1e-9);
        assert_eq!(r.segments[1].screen.as_ref().map(|c| c.aside), Some(true));
        assert_eq!(r.segments[1].screen.as_ref().and_then(|c| c.beside.clone()), Some((Some("Stranger".into()), Some(66))));
        assert_eq!(r.corrected, 0);
    }

    #[test]
    fn aviso_do_jogo_sai_e_fala_sem_legenda_fica() {
        let w = words(&[(5.0, "hands"), (5.2, "up"), (30.0, "somebody"), (30.3, "help"), (30.6, "me")]);
        let voice = vec![Segment::new(0, 5.0, 5.4, "hands up"), Segment::new(1, 30.0, 30.8, "somebody help me")];
        let lines = [
            screen(4.8, 6.0, Some("Lucia"), Some(186), "Hands up!", false),
            screen(12.0, 15.0, None, None, "Press to threaten the teller", false),
        ];
        let r = reconcile(&voice, &w, &lines);
        let texts: Vec<&str> = r.segments.iter().map(|s| s.source_text.as_str()).collect();
        assert_eq!(texts, ["Hands up!", "somebody help me"]);
        assert!(r.segments[1].screen.is_none());
        assert_eq!((r.heard, r.dropped, r.voice_only), (1, 1, 1));
        assert_eq!(r.segments.iter().map(|s| s.index).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_mesma_palavra_longe_no_tempo_nao_casa() {
        // "okay" dito aos 5 s não pode ir para a legenda dos 60 s.
        let w = words(&[(5.0, "okay")]);
        let voice = vec![Segment::new(0, 5.0, 5.2, "okay")];
        let lines = [screen(60.0, 61.0, Some("Stranger"), Some(300), "Okay.", false)];
        let r = reconcile(&voice, &w, &lines);
        assert_eq!(r.segments.len(), 2);
        assert!(r.segments[0].screen.is_none());
        assert_eq!(r.segments[1].screen.as_ref().map(|c| c.heard), Some(false));
    }

    #[test]
    fn sem_legenda_a_transcricao_fica_como_esta() {
        let voice = vec![Segment::new(0, 1.0, 2.0, "hello there")];
        let r = reconcile(&voice, &words(&[(1.0, "hello"), (1.4, "there")]), &[]);
        assert_eq!(r.segments.len(), 1);
        assert_eq!(r.segments[0].source_text, "hello there");
        assert_eq!(r.voice_only, 1);
    }

    fn cued(start: f64, label: Option<&str>, hue: Option<u16>, aside: bool, voice: &str, status: SpeakerStatus) -> Segment {
        let mut s = Segment::new(0, start, start + 1.0, "x");
        s.screen = (label.is_some() || aside).then(|| ScreenCue {
            label: label.map(str::to_string),
            hue,
            aside,
            heard: true,
            beside: None,
        });
        s.speaker = Some(Speaker(voice.into()));
        s.speaker_status = Some(status);
        s
    }

    #[test]
    fn a_legenda_decide_quem_fala_e_liga_o_estranho_ao_nome() {
        use SpeakerStatus::{Confirmed as C, Uncertain as U};
        let mut segs = vec![
            cued(1.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(2.0, Some("Stranger"), Some(294), false, "f2", C),
            cued(3.0, Some("Stranger"), Some(78), false, "f2", U), // voz baixa: a voz errou
            cued(4.0, Some("Stranger"), Some(306), false, "f2", C),
            cued(5.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(6.0, None, None, true, "f2", U),  // linha cinza
            cued(7.0, None, None, false, "f1", U), // só da transcrição
            cued(20.0, Some("Jason"), Some(66), false, "f2", C),
            cued(21.0, Some("Jason"), Some(66), false, "f2", C),
            cued(22.0, Some("Lucia"), Some(186), false, "f1", C),
            cued(23.0, Some("Lucia"), Some(186), false, "f1", C),
        ];
        let st = apply_cues(&mut segs);
        let who: Vec<&str> = segs.iter().map(|s| s.speaker.as_ref().unwrap().0.as_str()).collect();
        assert_eq!(
            who,
            [
                "tela:Lucia",
                "tela:Jason",
                "tela:Lucia",
                "tela:Jason",
                "tela:Lucia",
                "tela:Jason",
                "tela:Lucia",
                "tela:Jason",
                "tela:Jason",
                "tela:Lucia",
                "tela:Lucia"
            ]
        );
        assert_eq!(st.characters, 2);
        assert_eq!(st.resolved, 1); // a fala rotulada que estava em dúvida
        assert_eq!(st.reassigned, 1);
        // Com rótulo, confirmada; a cinza e a só da transcrição continuam em dúvida.
        assert_eq!(segs[2].speaker_status, Some(C));
        assert_eq!(segs[5].speaker_status, Some(U));
        assert_eq!(segs[6].speaker_status, Some(U));
    }

    #[test]
    fn fala_apagada_vai_para_quem_conversava_e_fica_em_duvida() {
        use SpeakerStatus::{Confirmed as C, Uncertain as U, Unknown as K};
        // Verde fala, roxo responde, verde fala de novo com uma linha cinza
        // embaixo: a cinza é do roxo, mesmo que a voz tenha dito outra coisa.
        let mut segs = vec![
            cued(1.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(2.0, Some("Stranger"), Some(300), false, "f2", C),
            cued(3.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(4.0, Some("Stranger"), Some(300), false, "f2", C),
            cued(5.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(6.0, Some("Stranger"), Some(300), false, "f2", C),
            cued(7.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(7.6, None, None, true, "f9", K),
        ];
        apply_cues(&mut segs);
        assert_eq!(segs[7].speaker, Some(Speaker("tela:Stranger 300".into())));
        assert_eq!(segs[7].speaker_status, Some(U));

        // A voz pôs a fala cinza colada na fala seguinte, do roxo; mas a
        // legenda diz que ela estava na tela com a do verde: é do roxo.
        let mut late = cued(8.05, None, None, true, "f9", K);
        late.screen.as_mut().unwrap().beside = Some((Some("Stranger".into()), Some(78)));
        let mut segs2 = segs[..7].to_vec();
        segs2.push(cued(8.0, Some("Stranger"), Some(300), false, "f2", C));
        segs2.push(late);
        apply_cues(&mut segs2);
        assert_eq!(segs2[8].speaker, Some(Speaker("tela:Stranger 300".into())));
    }

    #[test]
    fn cor_rara_num_nome_e_leitura_errada_e_nao_cria_outra_pessoa() {
        use SpeakerStatus::Confirmed as C;
        let mut segs: Vec<Segment> = (0..12).map(|i| cued(i as f64, Some("Lucia"), Some(186), false, "f1", C)).collect();
        segs.push(cued(12.0, Some("Lucia"), Some(30), false, "f1", C)); // cenário laranja atrás do nome
        segs.push(cued(13.0, Some("Lucia"), None, false, "f1", C));
        let st = apply_cues(&mut segs);
        assert_eq!(st.characters, 1);
        assert!(segs.iter().all(|s| s.speaker == Some(Speaker("tela:Lucia".into()))));
    }

    #[test]
    fn mesmo_rotulo_com_cores_diferentes_nunca_vira_uma_pessoa() {
        use SpeakerStatus::Confirmed as C;
        // A voz confundiu os dois (tudo "f1"), mas a legenda os separa.
        let mut segs = vec![
            cued(1.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(2.0, Some("Stranger"), Some(300), false, "f1", C),
            cued(3.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(4.0, Some("Stranger"), Some(300), false, "f1", C),
            cued(5.0, Some("Stranger"), Some(66), false, "f1", C),
            cued(6.0, Some("Stranger"), Some(300), false, "f1", C),
            cued(60.0, None, None, false, "f1", C),
        ];
        let st = apply_cues(&mut segs);
        assert_eq!(st.characters, 2);
        assert_eq!(segs[0].speaker, Some(Speaker("tela:Stranger 66".into())));
        assert_eq!(segs[1].speaker, Some(Speaker("tela:Stranger 300".into())));
        // A voz "f1" serve aos dois: a fala só da transcrição fica com o que a voz disse.
        assert_eq!(segs[6].speaker, Some(Speaker("f1".into())));
    }

    #[test]
    fn dois_nomes_na_mesma_conversa_nao_se_juntam_pela_voz() {
        use SpeakerStatus::Confirmed as C;
        // A voz deu o mesmo falante aos dois, mas eles se alternam: são dois.
        let mut segs = vec![
            cued(1.0, Some("Lucia"), Some(186), false, "f1", C),
            cued(2.0, Some("Jason"), Some(66), false, "f1", C),
            cued(3.0, Some("Lucia"), Some(186), false, "f1", C),
            cued(4.0, Some("Jason"), Some(66), false, "f1", C),
        ];
        assert_eq!(apply_cues(&mut segs).characters, 2);
        assert_ne!(segs[0].speaker, segs[1].speaker);
    }

    #[test]
    fn sem_legenda_nada_muda() {
        let mut segs = vec![cued(1.0, None, None, false, "f1", SpeakerStatus::Uncertain)];
        assert_eq!(apply_cues(&mut segs), CueStats::default());
        assert_eq!(segs[0].speaker, Some(Speaker("f1".into())));
    }

    #[test]
    fn srt_mostra_quem_fala() {
        let l = ScreenLine {
            start: 1.5,
            end: 3.25,
            label: Some("Cop".into()),
            hue: Some(152),
            text: "Do not move.".into(),
            aside: false,
            confidence: 0.9,
        };
        let a = ScreenLine { start: 2.0, end: 3.25, label: None, hue: None, text: "Idiot.".into(), aside: true, confidence: 0.9 };
        assert_eq!(
            to_srt(&[l, a]),
            "1\n00:00:01,500 --> 00:00:03,250\n[Cop] Do not move.\n\n2\n00:00:02,000 --> 00:00:03,250\n[outra pessoa] Idiot.\n\n"
        );
    }
}
