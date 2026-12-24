use serde::{Deserialize, Serialize};
use std::fmt;

/// Código de idioma (ISO 639-1, com região opcional). Ex.: `en`, `pt-BR`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Lang(pub String);

impl Lang {
    pub fn en() -> Self {
        Lang("en".into())
    }
    pub fn pt_br() -> Self {
        Lang("pt-BR".into())
    }
    /// Apenas a parte do idioma, sem região (`pt-BR` → `pt`).
    pub fn base(&self) -> &str {
        self.0.split(['-', '_']).next().unwrap_or(&self.0)
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Lang {
    fn from(s: &str) -> Self {
        Lang(s.to_string())
    }
}

/// Quão segura é a associação de uma fala a um personagem.
///
/// A dublagem nunca cria uma voz nova por causa de uma fala duvidosa: falas
/// `Uncertain` e `Unknown` ficam com o personagem mais parecido e são
/// listadas para revisão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeakerStatus {
    /// Parecida com um personagem e bem distante dos demais.
    Confirmed,
    /// Parecida com um personagem, mas sem folga: pode ser outro.
    Uncertain,
    /// Não se parece o bastante com ninguém, ou é curta demais para medir.
    Unknown,
}

/// Gênero da voz original, estimado pelo tom (f0) do trecho isolado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gender {
    Male,
    Female,
}

impl Gender {
    /// Classifica pela frequência fundamental mediana: vozes masculinas
    /// costumam ficar em 85–155 Hz e femininas em 165–255 Hz.
    pub fn from_f0(f0_hz: f32) -> Gender {
        if f0_hz < 165.0 {
            Gender::Male
        } else {
            Gender::Female
        }
    }
    /// Classifica pelo **piso** do tom: o 10º percentil do f0 de todos os
    /// quadros de voz do falante. A mediana engana com vozes expressivas — um
    /// homem contando uma história sobe a mediana para 150–170 Hz, em cima do
    /// corte — mas o piso separa: medido em quatro vozes masculinas (duas
    /// reais, duas sintéticas) ficou entre 107 e 121 Hz, com 18% a 34% dos
    /// quadros abaixo de 130 Hz; numa voz feminina sintética, 157 Hz e nenhum
    /// quadro abaixo de 130 Hz. É pouca voz feminina para calibrar: rever com
    /// mais gravações.
    pub fn from_low_f0(p10_hz: f32) -> Gender {
        if p10_hz < 140.0 {
            Gender::Male
        } else {
            Gender::Female
        }
    }

    pub fn label_pt(self) -> &'static str {
        match self {
            Gender::Male => "masculina",
            Gender::Female => "feminina",
        }
    }
}

/// Natureza do trecho: fala comum ou canto. Canto não vira TTS — a voz
/// original fica, e a tradução vai só para a legenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SegmentKind {
    #[default]
    Speech,
    Singing,
}

/// Identificador de falante produzido pela diarização.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Speaker(pub String);

impl Speaker {
    pub fn unknown() -> Self {
        Speaker("SPEAKER_00".into())
    }
}

/// Unidade de trabalho do pipeline: um trecho de fala com tempo de início/fim
/// no áudio original. Nasce na transcrição e vai sendo enriquecido a cada etapa.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    /// Índice sequencial no vídeo (ordem de reprodução).
    pub index: usize,
    /// Início em segundos no áudio original.
    pub start: f64,
    /// Fim em segundos no áudio original.
    pub end: f64,
    /// Falante (preenchido pela diarização; `None` se desligada).
    pub speaker: Option<Speaker>,
    /// Segurança da associação ao falante (`None` sem diarização ou se a
    /// engine não informa).
    #[serde(default)]
    pub speaker_status: Option<SpeakerStatus>,
    /// Semelhança (0..1) da voz do trecho com a do personagem atribuído.
    #[serde(default)]
    pub speaker_similarity: Option<f32>,
    /// Gênero estimado da voz original (para escolher a voz da dublagem).
    #[serde(default)]
    pub gender: Option<Gender>,
    /// Leitura do gênero pelo timbre da voz do falante inteiro, quando a
    /// identificação de falantes a mede: negativo masculino, positivo
    /// feminino, perto de zero incerto. Vale mais que o tom, que engana com
    /// vozes exaltadas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_gender: Option<f32>,
    /// Tom mediano (Hz) da voz original neste trecho (ou do falante).
    #[serde(default)]
    pub f0_hz: Option<f32>,
    /// "Brilho" da voz original: fração da energia acima de ~2 kHz (0..1).
    #[serde(default)]
    pub brightness: Option<f32>,
    /// Trecho tem sobreposição de falas detectada.
    pub overlapped: bool,
    /// Fala ou canto (ver [`SegmentKind`]).
    #[serde(default)]
    pub kind: SegmentKind,
    /// Texto no idioma original.
    pub source_text: String,
    /// Texto traduzido (preenchido pelo `Translator`).
    pub target_text: Option<String>,
    /// Caminho do WAV sintetizado para este segmento (preenchido pelo `Synthesizer`).
    pub dubbed_wav: Option<std::path::PathBuf>,
    /// Fator de velocidade aplicado para caber na janela (1.0 = sem ajuste).
    pub speed_factor: f32,
    /// Perfil do personagem na redublagem. Persistido uma vez em characters.json.
    #[serde(skip)]
    pub tuning: Option<crate::pipeline::VoiceTuning>,
    /// Assinatura do áudio sintetizado (texto + voz + modelo + parâmetros).
    /// Mesma assinatura, mesmo áudio: é o que permite redublar só o que mudou.
    #[serde(default)]
    pub audio_hash: Option<String>,
    /// O que a legenda da tela diz sobre esta fala, quando o texto veio dela.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenCue>,
}

/// Pista de quem fala, tirada da legenda que o vídeo mostra na tela.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenCue {
    /// Nome mostrado antes da fala ("Cop", "Lucia").
    pub label: Option<String>,
    /// Cor do rótulo (matiz, 0–359).
    pub hue: Option<u16>,
    /// Fala apagada e sem rótulo, mostrada junto com a de outra pessoa.
    pub aside: bool,
    /// `false` quando nenhuma palavra da fala foi reconhecida na voz: o
    /// horário veio de quando a legenda apareceu, que é menos preciso.
    pub heard: bool,
    /// Para a fala apagada: rótulo e cor da fala principal que estava na
    /// tela junto com ela. A fala apagada é de outra pessoa, não dessa.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<(Option<String>, Option<u16>)>,
}

impl Segment {
    pub fn new(index: usize, start: f64, end: f64, source_text: impl Into<String>) -> Self {
        Self {
            index,
            start,
            end,
            speaker: None,
            speaker_status: None,
            speaker_similarity: None,
            gender: None,
            voice_gender: None,
            f0_hz: None,
            brightness: None,
            overlapped: false,
            kind: SegmentKind::Speech,
            source_text: source_text.into(),
            target_text: None,
            dubbed_wav: None,
            speed_factor: 1.0,
            tuning: None,
            audio_hash: None,
            screen: None,
        }
    }

    /// Duração disponível para a dublagem, em segundos.
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn is_singing(&self) -> bool {
        self.kind == SegmentKind::Singing
    }
}

/// Divide trechos longos (> `max_secs`) em pedaços menores, repartindo o tempo
/// proporcionalmente aos caracteres. Tenta, nesta ordem: pontuação final
/// (`. ! ?`), vírgulas/ponto-e-vírgula e, por fim, contagem de palavras. Letra
/// de música e legenda automática raramente têm pontuação — sem isto, um bloco
/// de 20 s vira uma dublagem única impossível de encaixar.
pub fn split_long(segs: Vec<Segment>, max_secs: f64) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    for s in segs {
        if s.duration() <= max_secs {
            out.push(s);
            continue;
        }
        let parts = split_text(&s.source_text, s.duration(), max_secs);
        if parts.len() < 2 {
            out.push(s);
            continue;
        }
        let total_chars: usize = parts.iter().map(|t| t.chars().count()).sum::<usize>().max(1);
        let mut t = s.start;
        for (i, part) in parts.iter().enumerate() {
            let frac = part.chars().count() as f64 / total_chars as f64;
            let end = if i + 1 == parts.len() { s.end } else { t + s.duration() * frac };
            let mut piece = s.clone();
            piece.start = t;
            piece.end = end;
            piece.source_text = part.clone();
            piece.target_text = None;
            out.push(piece);
            t = end;
        }
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.index = i;
    }
    out
}

/// Limpa marcações de legenda que não são fala: `[Music]`, `[música]`,
/// `[Applause]`, `(risos)`, `♪`, o `>>` de troca de falante das legendas
/// automáticas do YouTube e hífens/pontos soltos. Sem isto o TTS lê "música"
/// e "gritando" em voz alta no meio das frases.
pub fn clean_caption_text(text: &str) -> String {
    // Palavras que, entre parênteses, indicam som e não fala.
    const SOUND_WORDS: &[&str] = &[
        "music",
        "música",
        "musica",
        "applause",
        "aplausos",
        "laughter",
        "laughs",
        "laughing",
        "risos",
        "risadas",
        "cheering",
        "cheers",
        "screaming",
        "screams",
        "gritando",
        "gritos",
        "grito",
        "inaudible",
        "inaudível",
        "silence",
        "silêncio",
        "sighs",
        "suspira",
        "noise",
        "ruído",
        "barulho",
        "instrumental",
        "singing",
        "cantando",
    ];
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '[' => {
                // Tudo entre colchetes é marcação de legenda.
                match chars[i..].iter().position(|&x| x == ']') {
                    Some(off) => {
                        i += off + 1;
                        out.push(' ');
                        continue;
                    }
                    None => {
                        i += 1;
                        continue;
                    }
                }
            }
            '(' => {
                if let Some(off) = chars[i..].iter().position(|&x| x == ')') {
                    let inner: String = chars[i + 1..i + off].iter().collect();
                    let inner_l = inner.trim().to_lowercase();
                    if SOUND_WORDS.iter().any(|w| inner_l == *w || inner_l.starts_with(&format!("{w} "))) {
                        i += off + 1;
                        out.push(' ');
                        continue;
                    }
                }
                out.push(c);
            }
            '♪' | '♫' | '♬' | '♩' => out.push(' '),
            _ => out.push(c),
        }
        i += 1;
    }
    let words: Vec<&str> =
        out.split_whitespace().filter(|w| !w.chars().all(|c| matches!(c, '>' | '-' | '–' | '—' | '.' | '…'))).collect();
    let joined = words.join(" ");
    // Pontuação órfã no começo (", e então" / ". Paciência").
    joined.trim_start_matches(|c: char| matches!(c, ',' | '.' | ';' | ':' | '-' | '–' | '—') || c.is_whitespace()).to_string()
}

/// `true` se o texto termina uma frase (`. ! ? …`, inclusive antes de aspas).
fn ends_sentence(text: &str) -> bool {
    let t = text.trim_end_matches(|c: char| matches!(c, '"' | '\'' | '”' | '’' | ')' | '»') || c.is_whitespace());
    matches!(t.chars().last(), Some('.' | '!' | '?' | '…'))
}

/// Junta pedaços de frase que a legenda cortou no meio ("ainda aprende a" /
/// "sobreviver."), para a tradução receber a frase inteira. Só junta trechos
/// colados no tempo (até 0,5 s de pausa; pausas maiores são da fala e ficam), do mesmo falante e tipo, enquanto o
/// total couber em `max_secs`. Traduzir pedaços soltos gera erros como
/// "Viking no escuro" e palavras inglesas sobrando no fim da linha.
pub fn merge_fragments(segs: Vec<Segment>, max_secs: f64) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    for s in segs {
        if let Some(last) = out.last_mut() {
            let gap = s.start - last.end;
            // Falas vindas da legenda da tela só se juntam se forem da mesma
            // pessoa segundo a própria legenda (mesmo rótulo e mesma cor).
            let same_cue = match (&last.screen, &s.screen) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    !a.aside && !b.aside && a.label == b.label && a.hue.is_some() == b.hue.is_some() && {
                        let d = a.hue.unwrap_or(0).abs_diff(b.hue.unwrap_or(0));
                        d.min(360 - d) <= crate::screen_subs::SAME_HUE
                    }
                }
                _ => false,
            };
            let same_speaker = last.speaker == s.speaker && last.kind == s.kind && same_cue;
            let fits = s.end - last.start <= max_secs;
            let continues =
                !ends_sentence(&last.source_text) || s.source_text.chars().next().map(|c| c.is_lowercase()).unwrap_or(false);
            if continues && same_speaker && fits && (-0.05..=0.5).contains(&gap) {
                last.source_text = format!("{} {}", last.source_text.trim_end(), s.source_text.trim_start());
                last.end = last.end.max(s.end);
                last.overlapped |= s.overlapped;
                continue;
            }
        }
        out.push(s);
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.index = i;
    }
    out
}

fn split_text(text: &str, duration: f64, max_secs: f64) -> Vec<String> {
    // Folga de 20%: as palavras não se repartem em pedaços exatamente iguais.
    let pieces_needed = (duration / (max_secs * 0.8)).ceil().max(2.0) as usize;
    // 1. Frases.
    let by_sentence = split_on(text, |c| matches!(c, '.' | '!' | '?'), 12);
    if by_sentence.len() >= 2 && longest_share(&by_sentence) * duration <= max_secs * 1.25 {
        return by_sentence;
    }
    // 2. Vírgulas e afins (dentro de cada frase).
    let by_clause: Vec<String> =
        by_sentence.iter().flat_map(|s| split_on(s, |c| matches!(c, ',' | ';' | ':' | '—'), 10)).collect();
    if by_clause.len() >= 2 && longest_share(&by_clause) * duration <= max_secs * 1.25 {
        return by_clause;
    }
    // 3. Palavras, em blocos de tamanho parecido.
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 4 {
        return vec![text.to_string()];
    }
    let n = pieces_needed.min(words.len() / 2).max(2);
    let per = (words.len() as f64 / n as f64).ceil() as usize;
    words.chunks(per.max(1)).map(|w| w.join(" ")).collect()
}

/// Corta o texto depois de cada caractere aceito por `is_sep` (seguido de
/// espaço ou fim), desde que o pedaço tenha ao menos `min_chars` caracteres.
fn split_on(text: &str, is_sep: impl Fn(char) -> bool, min_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        cur.push(c);
        let at_end = is_sep(c) && chars.get(i + 1).map(|n| n.is_whitespace()).unwrap_or(true);
        if at_end && cur.trim().chars().count() >= min_chars {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn longest_share(parts: &[String]) -> f64 {
    let total: usize = parts.iter().map(|p| p.chars().count()).sum::<usize>().max(1);
    parts.iter().map(|p| p.chars().count()).max().unwrap_or(0) as f64 / total as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_long_uses_sentences_first() {
        let s = Segment::new(0, 0.0, 20.0, "First sentence is here. Second one follows it! Third one ends?");
        let out = split_long(vec![s], 8.0);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].start, 0.0);
        assert_eq!(out[2].end, 20.0);
        assert!(out[1].start > out[0].start && out[1].end > out[1].start);
        assert_eq!(out.iter().map(|s| s.index).collect::<Vec<_>>(), vec![0, 1, 2]);
    }

    #[test]
    fn split_long_falls_back_to_commas_and_words() {
        // Letra sem pontuação final, com vírgulas.
        let s = Segment::new(0, 0.0, 20.6, "we drove along the coast, the radio was loud, nobody wanted to go home");
        let out = split_long(vec![s], 8.0);
        assert_eq!(out.len(), 3);
        // Sem pontuação nenhuma: quebra por palavras.
        let s = Segment::new(0, 0.0, 16.0, "one two three four five six seven eight nine ten eleven twelve");
        let out = split_long(vec![s], 8.0);
        assert!(out.len() >= 2, "{out:?}");
        assert!(out.iter().all(|p| p.duration() <= 8.5));
    }

    #[test]
    fn split_long_keeps_short_segments() {
        let out = split_long(vec![Segment::new(0, 0.0, 5.0, "short one"), Segment::new(1, 5.0, 7.0, "and two")], 8.0);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn clean_caption_removes_sound_tags_and_markers() {
        assert_eq!(clean_caption_text(">> >> If you take my walls down,"), "If you take my walls down,");
        assert_eq!(clean_caption_text("I don't need [Music] to win."), "I don't need to win.");
        assert_eq!(clean_caption_text("survive. [screaming]"), "survive.");
        assert_eq!(clean_caption_text("♪ hold on ♪ (laughs) ok"), "hold on ok");
        assert_eq!(clean_caption_text("-. Patience, caught it soon"), "Patience, caught it soon");
        // Parênteses com fala de verdade ficam.
        assert_eq!(clean_caption_text("he said (quietly) no"), "he said (quietly) no");
        assert_eq!(clean_caption_text("[Music]"), "");
    }

    #[test]
    fn merge_fragments_joins_cut_sentences() {
        let segs = vec![
            Segment::new(0, 26.6, 30.0, "Walking in the dark, still learning to"),
            Segment::new(1, 30.0, 32.0, "survive."),
            Segment::new(2, 32.2, 35.0, "Next line starts here."),
        ];
        let out = merge_fragments(segs, 8.0);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0].source_text, "Walking in the dark, still learning to survive.");
        assert_eq!(out[0].start, 26.6);
        assert_eq!(out[0].end, 32.0);
        assert_eq!(out[1].index, 1);
    }

    #[test]
    fn merge_fragments_keeps_screen_lines_of_different_people_apart() {
        let cue = |label: &str, hue: u16, aside: bool| {
            Some(ScreenCue { label: Some(label.into()), hue: Some(hue), aside, heard: true, beside: None })
        };
        let line = |i: usize, a: f64, b: f64, t: &str, c: Option<ScreenCue>| {
            let mut s = Segment::new(i, a, b, t);
            s.screen = c;
            s
        };
        // Mesma pessoa (verde 66 e 78 são a mesma cor): junta a frase cortada.
        let out = merge_fragments(
            vec![
                line(0, 0.0, 2.0, "Yeah, he wanted to drive,", cue("Stranger", 78, false)),
                line(1, 2.1, 4.0, "but he drives badly.", cue("Stranger", 66, false)),
            ],
            8.0,
        );
        assert_eq!(out.len(), 1);
        assert!(out[0].screen.is_some());
        // Outra cor, outra pessoa: não junta, mesmo sem ponto final.
        let out = merge_fragments(
            vec![
                line(0, 0.0, 2.0, "Oh, yeah? Well, you're pretty", cue("Stranger", 300, false)),
                line(1, 2.1, 4.0, "don't you call me crazy.", cue("Stranger", 66, false)),
            ],
            8.0,
        );
        assert_eq!(out.len(), 2);
        // Fala da legenda não se junta com fala só da transcrição.
        let out = merge_fragments(
            vec![line(0, 0.0, 2.0, "and then", cue("Cop", 150, false)), line(1, 2.1, 4.0, "we left.", None)],
            8.0,
        );
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn merge_fragments_respects_gaps_and_max() {
        // Pausa longa: não junta.
        let out = merge_fragments(vec![Segment::new(0, 0.0, 2.0, "and then"), Segment::new(1, 4.0, 6.0, "we left.")], 8.0);
        assert_eq!(out.len(), 2);
        // Passaria do máximo: não junta.
        let out = merge_fragments(vec![Segment::new(0, 0.0, 6.0, "a long line"), Segment::new(1, 6.0, 10.0, "goes on")], 8.0);
        assert_eq!(out.len(), 2);
    }
}
