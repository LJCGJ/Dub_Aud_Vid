//! Catálogo unificado de vozes (Piper + Kokoro) e o roteador que escolhe a voz
//! pelo gênero estimado de cada trecho.

use crate::project::Character;
use anyhow::Context;
use dub_core::engines::{Engine, EngineInfo, Synthesizer};
use dub_core::{AudioBuffer, Gender, Lang, Result, Segment};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

/// Nome especial: escolhe masculina/feminina por trecho.
pub const AUTO_VOICE: &str = "auto";
pub const DEFAULT_MALE_VOICE: &str = "pt_BR-faber-medium";
pub const DEFAULT_FEMALE_VOICE: &str = "pf_dora";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceInfo {
    /// Nome a passar em `--voice`.
    pub name: String,
    /// `auto`, `piper` ou `kokoro`.
    pub engine: String,
    /// `masculina`, `feminina` ou `automática`.
    pub gender: String,
    pub description: String,
    pub installed: bool,
    /// Tamanho do download se não estiver instalada (MB).
    pub download_mb: u32,
}

/// Todas as vozes conhecidas, com a automática primeiro.
pub fn list() -> Vec<VoiceInfo> {
    let mut out = vec![VoiceInfo {
        name: AUTO_VOICE.into(),
        engine: "auto".into(),
        gender: "automática".into(),
        description: format!(
            "Detecta se cada voz original é masculina ou feminina e usa {DEFAULT_MALE_VOICE} / {DEFAULT_FEMALE_VOICE}"
        ),
        installed: true,
        download_mb: 0,
    }];
    let kokoro_installed = kokoro_installed();
    #[cfg(feature = "native")]
    for (name, gender, desc) in dub_native::kokoro::PT_VOICES {
        out.push(VoiceInfo {
            name: (*name).into(),
            engine: "kokoro".into(),
            gender: (*gender).into(),
            description: (*desc).into(),
            installed: kokoro_installed,
            download_mb: if kokoro_installed { 0 } else { 197 },
        });
    }
    let _ = kokoro_installed;
    for (entry, status) in dub_models::summary()
        .into_iter()
        .find(|(k, _)| *k == dub_core::paths::ModelKind::Voice)
        .map(|(_, v)| v)
        .unwrap_or_default()
    {
        let installed = matches!(status, dub_models::InstallStatus::Installed(_));
        let gender = if entry.description.to_ascii_lowercase().contains("feminina") { "feminina" } else { "masculina" };
        out.push(VoiceInfo {
            name: entry.name.clone(),
            engine: "piper".into(),
            gender: gender.into(),
            description: format!("{} (Piper)", entry.description),
            installed,
            download_mb: if installed { 0 } else { entry.total_mb() },
        });
    }
    out
}

/// As vozes fixadas no projeto entram no elenco mesmo quando não seriam
/// escolhidas automaticamente (por exemplo, uma voz Piper de qualidade low).
pub(crate) fn automatic_voice_names(male: &str, female: &str, catalog: &[VoiceInfo], characters: &[Character]) -> Vec<String> {
    let mut wanted = vec![male.to_string(), female.to_string()];
    for voice in catalog {
        if voice.engine == "piper"
            && voice.installed
            && voice.name.starts_with("pt_BR")
            && !voice.name.contains("-low")
            && !wanted.contains(&voice.name)
        {
            wanted.push(voice.name.clone());
        }
    }
    for voice in characters.iter().filter_map(|c| c.voice_id.as_ref()) {
        if !wanted.contains(voice) {
            wanted.push(voice.clone());
        }
    }
    wanted
}

pub(crate) fn pin_project_voices(synth: &dyn Synthesizer, characters: &[Character]) -> anyhow::Result<()> {
    for c in characters {
        if let Some(voice) = &c.voice_id {
            synth
                .pin_voice(&c.character_id, voice)
                .with_context(|| format!("personagem '{}' ({}): voz '{voice}' indisponível", c.name, c.character_id))?;
        }
    }
    Ok(())
}

pub fn kokoro_installed() -> bool {
    #[cfg(feature = "native")]
    {
        dub_native::KokoroSynthesizer::model_available()
    }
    #[cfg(not(feature = "native"))]
    {
        false
    }
}

/// Entrada do catálogo necessária para baixar uma voz que falta.
pub fn catalog_entry_for(voice: &str) -> Option<dub_models::ModelEntry> {
    if is_kokoro_voice(voice) {
        return dub_models::find("kokoro-v1.0");
    }
    dub_models::find(voice)
}

pub fn is_kokoro_voice(name: &str) -> bool {
    #[cfg(feature = "native")]
    {
        dub_native::kokoro::is_kokoro_voice(name)
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = name;
        false
    }
}

/// Tom típico (Hz) de cada voz conhecida, medido com o mesmo estimador (YIN)
/// usado nos trechos originais. Serve para escolher a voz mais próxima do
/// falante e para o deslocamento fino de tom ficar pequeno.
pub fn typical_f0(voice: &str) -> f32 {
    match voice {
        "pf_dora" => 188.0,
        "pm_alex" => 130.0,
        "pm_santa" => 135.0,
        "pf_bela" => 192.0,
        "pf_isa" => 198.0,
        "pt_BR-faber-medium" => 188.0,
        "pt_BR-edresson-low" => 120.0,
        "pt_BR-cadu-medium" => 125.0,
        "pt_BR-jeff-medium" => 125.0,
        v if is_kokoro_voice(v) && v.as_bytes()[1] == b'f' => 200.0,
        _ => 130.0,
    }
}

/// Voz de reserva: só entra quando as outras do mesmo gênero já têm dono.
/// São as misturas do Kokoro e as vozes do Piper, que soam mais artificiais
/// que as do Kokoro (o Leonardo ouviu a diferença no teste de 21/12). As
/// duas vozes escolhidas para o trabalho nunca são reserva, para o primeiro
/// personagem de cada gênero continuar com a de sempre.
pub fn is_reserve(voice: &str, male: &str, female: &str) -> bool {
    if voice == male || voice == female {
        return false;
    }
    #[cfg(feature = "native")]
    let blend = dub_native::kokoro::is_blend(voice);
    #[cfg(not(feature = "native"))]
    let blend = false;
    blend || !is_kokoro_voice(voice)
}

pub fn gender_of(voice: &str) -> Gender {
    if voice == "pf_dora" || (is_kokoro_voice(voice) && voice.as_bytes()[1] == b'f') {
        Gender::Female
    } else {
        Gender::Male
    }
}

/// Como uma voz candidata é sintetizada.
pub enum VoiceBackend {
    /// Um sintetizador dedicado (Piper: um modelo por voz).
    Own(Arc<dyn Synthesizer>),
    /// Uma voz do Kokoro compartilhando o mesmo modelo carregado.
    #[cfg(feature = "native")]
    Kokoro(Arc<dub_native::KokoroSynthesizer>),
}

pub struct VoiceCandidate {
    pub name: String,
    pub gender: Gender,
    pub f0: f32,
    /// Só usada quando as outras do mesmo gênero acabam.
    pub reserve: bool,
    pub backend: VoiceBackend,
}

impl VoiceCandidate {
    fn synthesize(&self, seg: &Segment, text: &str, lang: &Lang, speaker_ref: Option<&Path>, speed: f32) -> Result<AudioBuffer> {
        match &self.backend {
            VoiceBackend::Own(s) => s.synthesize_segment(seg, text, lang, speaker_ref, speed),
            #[cfg(feature = "native")]
            VoiceBackend::Kokoro(k) => k.synthesize_with_voice(&self.name, text, lang, speed),
        }
    }
    fn fingerprint(&self, seg: &Segment) -> Option<String> {
        match &self.backend {
            VoiceBackend::Own(s) => s.fingerprint(seg),
            #[cfg(feature = "native")]
            VoiceBackend::Kokoro(k) => Some(k.voice_fingerprint(&self.name)),
        }
    }
    fn device(&self) -> String {
        match &self.backend {
            VoiceBackend::Own(s) => s.info().device,
            #[cfg(feature = "native")]
            VoiceBackend::Kokoro(k) => k.info().device,
        }
    }
}

/// Escolhe, por trecho, a voz candidata do mesmo gênero com o tom mais
/// próximo do falante original — e o pipeline ainda afina o resto (±4
/// semitons). Resultado: cada falante ganha uma voz, como no YouTube.
pub struct VoiceRouter {
    pub candidates: Vec<VoiceCandidate>,
    /// Voz já dada a cada falante: o personagem mantém a mesma voz do começo
    /// ao fim, e dois personagens só dividem uma voz quando o elenco acaba.
    cast: std::sync::Mutex<std::collections::HashMap<String, usize>>,
}

impl VoiceRouter {
    pub fn new(candidates: Vec<VoiceCandidate>) -> Self {
        Self { candidates, cast: Default::default() }
    }

    /// Índice da candidata para um trecho. Com falante identificado, a escolha
    /// é feita uma vez por falante: entre as vozes do mesmo gênero ainda sem
    /// dono, a de tom mais próximo (as de reserva só depois das outras); se
    /// todas têm dono, a mais próxima.
    fn pick_index(&self, speaker: Option<&str>, gender: Option<Gender>, f0: Option<f32>) -> usize {
        let mut cast = self.cast.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = speaker.and_then(|s| cast.get(s).copied()) {
            return i;
        }
        let same: Vec<usize> = match gender {
            Some(g) => (0..self.candidates.len()).filter(|i| self.candidates[*i].gender == g).collect(),
            None => (0..self.candidates.len()).collect(),
        };
        let pool: Vec<usize> = if same.is_empty() { (0..self.candidates.len()).collect() } else { same };
        let dist = |i: usize| match f0 {
            Some(f) => (self.candidates[i].f0.ln() - f.ln()).abs(),
            None => 0.0,
        };
        let nearest = |ids: &[usize]| ids.iter().copied().min_by(|a, b| dist(*a).partial_cmp(&dist(*b)).unwrap());
        let free: Vec<usize> = pool.iter().copied().filter(|i| !cast.values().any(|v| v == i)).collect();
        let ready: Vec<usize> = free.iter().copied().filter(|i| !self.candidates[*i].reserve).collect();
        let chosen = nearest(&ready).or_else(|| nearest(&free)).or_else(|| nearest(&pool)).unwrap_or(0);
        if let Some(s) = speaker {
            cast.insert(s.to_string(), chosen);
            tracing::info!(falante = s, voz = %self.candidates[chosen].name, "voz atribuída ao falante");
        }
        chosen
    }

    fn pick(&self, speaker: Option<&str>, gender: Option<Gender>, f0: Option<f32>) -> &VoiceCandidate {
        &self.candidates[self.pick_index(speaker, gender, f0)]
    }
}

impl Engine for VoiceRouter {
    fn info(&self) -> EngineInfo {
        let names: Vec<String> = self
            .candidates
            .iter()
            .map(|c| format!("{} {}", c.name, if c.gender == Gender::Female { "♀" } else { "♂" }))
            .collect();
        let mut devices: Vec<String> = self.candidates.iter().map(|c| c.device()).collect();
        devices.sort();
        devices.dedup();
        EngineInfo { name: "auto".into(), model: names.join(" / "), device: devices.join(" / ") }
    }
}

impl Synthesizer for VoiceRouter {
    fn synthesize(&self, text: &str, lang: &Lang, speaker_ref: Option<&Path>, speed: f32) -> Result<AudioBuffer> {
        let seg = Segment::new(0, 0.0, 0.0, "");
        self.pick(None, None, None).synthesize(&seg, text, lang, speaker_ref, speed)
    }

    fn synthesize_segment(
        &self,
        segment: &Segment,
        text: &str,
        lang: &Lang,
        speaker_ref: Option<&Path>,
        speed: f32,
    ) -> Result<AudioBuffer> {
        self.pick(segment.speaker.as_ref().map(|s| s.0.as_str()), segment.gender, segment.f0_hz).synthesize(
            segment,
            text,
            lang,
            speaker_ref,
            speed,
        )
    }

    fn supports_speed(&self) -> bool {
        true
    }

    fn voice_for(&self, segment: &Segment) -> Option<String> {
        Some(self.pick(segment.speaker.as_ref().map(|s| s.0.as_str()), segment.gender, segment.f0_hz).name.clone())
    }

    fn voices(&self) -> Vec<String> {
        self.candidates.iter().map(|c| c.name.clone()).collect()
    }

    fn pin_voice(&self, speaker: &str, voice: &str) -> Result<()> {
        let Some(i) = self.candidates.iter().position(|c| c.name == voice) else {
            return Err(dub_core::DubError::EngineUnavailable {
                engine: "auto".into(),
                reason: format!("voz '{voice}' não está instalada (disponíveis: {})", self.voices().join(", ")),
            });
        };
        self.cast.lock().unwrap_or_else(|e| e.into_inner()).insert(speaker.to_string(), i);
        Ok(())
    }

    fn fingerprint(&self, segment: &Segment) -> Option<String> {
        self.pick(segment.speaker.as_ref().map(|s| s.0.as_str()), segment.gender, segment.f0_hz).fingerprint(segment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dub_core::engines::{Engine, EngineInfo, Synthesizer};

    struct Silent;
    impl Engine for Silent {
        fn info(&self) -> EngineInfo {
            EngineInfo { name: "silent".into(), model: "-".into(), device: "cpu".into() }
        }
    }
    impl Synthesizer for Silent {
        fn synthesize(&self, _: &str, _: &Lang, _: Option<&Path>, _: f32) -> Result<AudioBuffer> {
            Ok(AudioBuffer::new(16_000, vec![0.0; 160]))
        }
    }

    fn router() -> VoiceRouter {
        let mk = |name: &str, gender: Gender, f0: f32| VoiceCandidate {
            name: name.into(),
            gender,
            f0,
            reserve: name.starts_with("reserva"),
            backend: VoiceBackend::Own(Arc::new(Silent)),
        };
        VoiceRouter::new(vec![
            mk("grave", Gender::Male, 110.0),
            mk("media", Gender::Male, 130.0),
            mk("ela", Gender::Female, 200.0),
        ])
    }

    #[test]
    fn each_speaker_keeps_one_voice_and_voices_are_not_shared_while_free() {
        let r = router();
        // Dois homens de tom parecido: vozes diferentes.
        let a = r.pick_index(Some("falante-1"), Some(Gender::Male), Some(128.0));
        let b = r.pick_index(Some("falante-2"), Some(Gender::Male), Some(126.0));
        assert_ne!(a, b);
        // O mesmo falante, com outro tom medido depois, mantém a voz.
        assert_eq!(r.pick_index(Some("falante-1"), Some(Gender::Male), Some(105.0)), a);
        // Mulher recebe a voz feminina.
        assert_eq!(r.candidates[r.pick_index(Some("falante-3"), Some(Gender::Female), Some(210.0))].name, "ela");
        // O cadastro de personagens manda: voz fixada vale mais que a escolha.
        r.pin_voice("falante-1", "ela").unwrap();
        assert_eq!(r.candidates[r.pick_index(Some("falante-1"), Some(Gender::Male), Some(128.0))].name, "ela");
        assert!(r.pin_voice("falante-1", "inexistente").is_err());
        r.pin_voice("falante-1", &r.candidates[a].name.clone()).unwrap();
        // Terceiro homem: elenco masculino esgotado, reaproveita a mais próxima.
        let c = r.pick_index(Some("falante-4"), Some(Gender::Male), Some(112.0));
        assert_eq!(r.candidates[c].name, "grave");
    }

    #[test]
    fn vozes_do_piper_e_misturas_sao_reserva_menos_as_escolhidas() {
        let (m, f) = (DEFAULT_MALE_VOICE, "pf_dora");
        assert!(!is_reserve(m, m, f) && !is_reserve(f, m, f));
        assert!(is_reserve("pt_BR-cadu-medium", m, f) && is_reserve("pt_BR-jeff-medium", m, f));
        // Quem escolhe o cadu como voz masculina fica com ele em primeiro.
        assert!(!is_reserve("pt_BR-cadu-medium", "pt_BR-cadu-medium", f));
        #[cfg(feature = "native")]
        {
            assert!(!is_reserve("pm_alex", m, f) && !is_reserve("pm_santa", m, f));
            assert!(is_reserve("pf_bela", m, f));
        }
    }

    #[test]
    fn a_voz_de_reserva_so_entra_quando_as_prontas_acabam() {
        let mk = |name: &str, f0: f32| VoiceCandidate {
            name: name.into(),
            gender: Gender::Female,
            f0,
            reserve: name.starts_with("reserva"),
            backend: VoiceBackend::Own(Arc::new(Silent)),
        };
        // A reserva tem o tom mais próximo das duas mulheres, e mesmo assim
        // a primeira fica com a voz pronta.
        let r = VoiceRouter::new(vec![mk("reserva", 200.0), mk("pronta", 180.0)]);
        let a = r.pick_index(Some("falante-1"), Some(Gender::Female), Some(205.0));
        let b = r.pick_index(Some("falante-2"), Some(Gender::Female), Some(205.0));
        assert_eq!((r.candidates[a].name.as_str(), r.candidates[b].name.as_str()), ("pronta", "reserva"));
    }

    #[test]
    fn project_voices_are_included_and_pinned_even_outside_automatic_cast() {
        let voice = |name: &str, installed: bool| VoiceInfo {
            name: name.into(),
            engine: "piper".into(),
            gender: "masculina".into(),
            description: String::new(),
            installed,
            download_mb: 0,
        };
        let catalog = [voice("pt_BR-edresson-low", true), voice("pt_BR-cadu-medium", true), voice("pt_BR-jeff-medium", false)];
        let mut character = Character {
            character_id: "CHAR_001".into(),
            name: "Marcus".into(),
            speaker_id: None,
            voice_id: Some("pt_BR-edresson-low".into()),
            gender: None,
            f0_hz: None,
            tuning: None,
            gender_reviewed: false,
        };
        let ordinary = automatic_voice_names(DEFAULT_MALE_VOICE, DEFAULT_FEMALE_VOICE, &catalog, &[]);
        assert!(!ordinary.iter().any(|v| v == "pt_BR-edresson-low"));
        assert!(ordinary.iter().any(|v| v == "pt_BR-cadu-medium"));
        let wanted = automatic_voice_names(DEFAULT_MALE_VOICE, DEFAULT_FEMALE_VOICE, &catalog, &[character.clone()]);
        assert_eq!(wanted.iter().filter(|v| *v == "pt_BR-edresson-low").count(), 1);
        assert!(!wanted.iter().any(|v| v == "pt_BR-jeff-medium"));

        let mut r = router();
        r.candidates.push(VoiceCandidate {
            name: "pt_BR-edresson-low".into(),
            gender: Gender::Male,
            f0: 120.0,
            reserve: false,
            backend: VoiceBackend::Own(Arc::new(Silent)),
        });
        pin_project_voices(&r, &[character.clone()]).unwrap();
        assert_eq!(r.pick(Some("CHAR_001"), Some(Gender::Female), Some(200.0)).name, "pt_BR-edresson-low");

        character.voice_id = Some("voz_ausente".into());
        let wanted = automatic_voice_names(DEFAULT_MALE_VOICE, DEFAULT_FEMALE_VOICE, &catalog, &[character.clone()]);
        assert!(wanted.iter().any(|v| v == "voz_ausente"));
        let empty = VoiceRouter::new(Vec::new());
        let err = pin_project_voices(&empty, &[character]).unwrap_err().to_string();
        assert!(err.contains("Marcus") && err.contains("CHAR_001") && err.contains("voz_ausente"), "{err}");
    }
}
