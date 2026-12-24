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

use serde::{Deserialize, Serialize};

/// Confiança mínima do leitor para uma linha contar. O que o leitor "lê" no
/// cenário fica abaixo de 0,4; as falas de verdade, acima de 0,85.
pub const MIN_CONFIDENCE: f32 = 0.6;
/// Diferença de claridade (0–255) para uma linha sem rótulo ser a fala
/// apagada de outra pessoa. Medido: texto principal perto de 245, linha
/// cinza perto de 160.
const ASIDE_DIMMER_BY: u8 = 45;
/// Semelhança mínima (0 a 1) para duas leituras serem a mesma fala.
const SAME_LINE: f32 = 0.75;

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
