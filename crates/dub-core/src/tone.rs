//! Resumo do tom de uma voz, para quem não é técnico de áudio: a altura
//! principal em Hz e em nota musical, se é grave, média ou aguda, a faixa do
//! mais grave ao mais agudo e quanta confiança a leitura merece.
//!
//! Usa o mesmo detector (YIN) que decide a voz masculina ou feminina e o
//! ajuste por personagem: um medidor só para o app, a CLI e o relatório.
use crate::AudioBuffer;
use serde::Serialize;

/// Faixa que o detector enxerga: uma voz ou um instrumento solo.
pub const MIN_HZ: f32 = 60.0;
pub const MAX_HZ: f32 = 400.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Register {
    Grave,
    Media,
    Aguda,
}

impl Register {
    /// Limites para voz falada: abaixo de 140 Hz ficam as vozes masculinas
    /// típicas; acima de 220 Hz, as femininas agudas e as infantis.
    pub fn of(hz: f32) -> Self {
        if hz < 140.0 {
            Self::Grave
        } else if hz < 220.0 {
            Self::Media
        } else {
            Self::Aguda
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Grave => "grave",
            Self::Media => "média",
            Self::Aguda => "aguda",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Alta,
    Media,
    Baixa,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Alta => "leitura confiável (voz clara na maior parte do trecho)",
            Self::Media => "leitura aproximada (parte do trecho tem pausas, ruído ou fundo)",
            Self::Baixa => "confiança baixa (muito ruído, música ou pouca voz limpa)",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ToneSummary {
    /// Tom principal: a mediana dos quadros com voz.
    pub median_hz: f32,
    /// Do mais grave ao mais agudo, sem os picos isolados (10% e 90%).
    pub low_hz: f32,
    pub high_hz: f32,
    /// Nota musical do tom principal, da mais grave e da mais aguda.
    pub note: String,
    pub low_note: String,
    pub high_note: String,
    pub register: Register,
    /// Distância entre `low_hz` e `high_hz`, em semitons.
    pub range_semitones: f32,
    /// Fração dos quadros com som em que o detector achou uma altura (0 a 1).
    pub voiced: f32,
    pub confidence: Confidence,
}

/// Nome da nota mais próxima, com a oitava científica (Lá4 = 440 Hz).
pub fn note_name(hz: f32) -> String {
    const NAMES: [&str; 12] = ["Dó", "Dó♯", "Ré", "Ré♯", "Mi", "Fá", "Fá♯", "Sol", "Sol♯", "Lá", "Lá♯", "Si"];
    let midi = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

/// "118 Hz" abaixo de 1.000 Hz e "1,42 kHz" a partir daí.
pub fn format_hz(hz: f32) -> String {
    if hz < 1000.0 {
        format!("{hz:.0} Hz")
    } else {
        format!("{:.2} kHz", hz / 1000.0).replace('.', ",")
    }
}

/// Distância de `from` até `to` em semitons (positivo: `to` é mais agudo).
pub fn semitones(from: f32, to: f32) -> f32 {
    12.0 * (to / from).log2()
}

/// O resumo do tom de um trecho. `None` quando não há voz mensurável.
pub fn summarize(audio: &AudioBuffer) -> Option<ToneSummary> {
    let (mut f0s, active) = audio.resampled(16_000).f0_scan();
    if f0s.len() < 5 || active == 0 {
        return None;
    }
    let voiced = f0s.len() as f32 / active as f32;
    f0s.sort_by(f32::total_cmp);
    let median_hz = f0s[f0s.len() / 2];
    // Erro de oitava do detector: quadros a mais de uma oitava da mediana não
    // entram na faixa.
    let near: Vec<f32> = f0s.iter().copied().filter(|f| (semitones(median_hz, *f)).abs() <= 12.0).collect();
    let at = |q: f32| near[((near.len() - 1) as f32 * q).round() as usize];
    let (low_hz, high_hz) = (at(0.10), at(0.90));
    // Meio segundo de voz é o mínimo para chamar de confiável (quadros de 20 ms).
    let confidence = if voiced >= 0.5 && f0s.len() >= 25 {
        Confidence::Alta
    } else if voiced >= 0.25 && f0s.len() >= 10 {
        Confidence::Media
    } else {
        Confidence::Baixa
    };
    Some(ToneSummary {
        median_hz,
        low_hz,
        high_hz,
        note: note_name(median_hz),
        low_note: note_name(low_hz),
        high_note: note_name(high_hz),
        register: Register::of(median_hz),
        range_semitones: semitones(low_hz, high_hz),
        voiced,
        confidence,
    })
}

impl ToneSummary {
    /// Uma linha para leigos: "Voz grave · 118 Hz (Lá♯2) · de 95 Hz (Sol2) a 162 Hz (Mi3)".
    pub fn line(&self) -> String {
        format!(
            "Voz {} · {} ({}) · de {} ({}) a {} ({})",
            self.register.label(),
            format_hz(self.median_hz),
            self.note,
            format_hz(self.low_hz),
            self.low_note,
            format_hz(self.high_hz),
            self.high_note
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32) -> AudioBuffer {
        let sr = 16_000;
        let n = (sr as f32 * secs) as usize;
        // Fundamental com dois harmônicos, como uma voz.
        let samples = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let w = 2.0 * std::f32::consts::PI * hz * t;
                0.3 * w.sin() + 0.15 * (2.0 * w).sin() + 0.08 * (3.0 * w).sin()
            })
            .collect();
        AudioBuffer::new(sr, samples)
    }

    #[test]
    fn nomes_das_notas_e_unidades() {
        assert_eq!(note_name(440.0), "Lá4");
        assert_eq!(note_name(110.0), "Lá2");
        assert_eq!(note_name(261.63), "Dó4");
        assert_eq!(note_name(116.54), "Lá♯2");
        assert_eq!(format_hz(118.4), "118 Hz");
        assert_eq!(format_hz(1420.0), "1,42 kHz");
        assert!((semitones(110.0, 220.0) - 12.0).abs() < 1e-4);
    }

    #[test]
    fn uma_voz_grave_e_uma_aguda_sao_lidas_como_tal() {
        let low = summarize(&tone(110.0, 2.0)).unwrap();
        assert!((low.median_hz - 110.0).abs() < 3.0, "{}", low.median_hz);
        assert_eq!((low.register, low.note.as_str(), low.confidence), (Register::Grave, "Lá2", Confidence::Alta));
        assert!(low.range_semitones < 1.0);
        assert!(low.line().starts_with("Voz grave · 1"), "{}", low.line());

        let high = summarize(&tone(250.0, 2.0)).unwrap();
        assert_eq!(high.register, Register::Aguda);
        assert_eq!(summarize(&tone(180.0, 2.0)).unwrap().register, Register::Media);
    }

    #[test]
    fn silencio_e_ruido_nao_viram_um_tom() {
        assert!(summarize(&AudioBuffer::silence(16_000, 2.0)).is_none());
        // Ruído branco determinístico: sem altura definida.
        let mut seed = 12345u32;
        let noise: Vec<f32> = (0..32_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        let read = summarize(&AudioBuffer::new(16_000, noise));
        assert!(read.as_ref().is_none_or(|t| t.confidence == Confidence::Baixa), "{read:?}");
    }
}
