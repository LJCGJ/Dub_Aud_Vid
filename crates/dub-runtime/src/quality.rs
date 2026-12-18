//! Níveis de qualidade, como os de um jogo: do Mínimo, que roda em quase
//! qualquer máquina com resultado mais simples, ao Ultra, que pede GPU
//! dedicada. Cada nível é um pacote de escolhas (modelo de transcrição,
//! separação de voz e fundo); o Dub recomenda o mais alto que a máquina
//! aguenta, e cada escolha continua podendo ser trocada à mão.

use crate::engines::EngineChoice;
use crate::recommend::Recommendation;
use dub_core::Backend;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Minimum,
    Medium,
    High,
    Ultra,
}

/// O que um nível liga e o que ele pede da máquina.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityPreset {
    pub quality: Quality,
    pub label: String,
    /// Modelo do whisper (o Mínimo usa um modelo só de inglês).
    pub whisper_model: String,
    /// Separa voz e fundo; sem isso, o áudio original fica abaixado sob a fala.
    pub separate: bool,
    /// O que muda no resultado, em uma linha.
    pub summary: String,
    /// RAM livre mínima, em GB, para o nível rodar sem apertar a máquina: o
    /// pico medido numa dublagem (1,7 GB no Mínimo, 3,0 GB no Médio e 4,1 GB
    /// no Alto, em CPU) mais folga. O do Ultra repete o do Alto, sem medição.
    pub min_free_ram_gb: f64,
    pub min_threads: usize,
    /// VRAM mínima de uma GPU dedicada, em GB (`None`: não precisa de GPU).
    pub min_vram_gb: Option<f64>,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Minimum, Quality::Medium, Quality::High, Quality::Ultra];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Minimum => "Mínimo",
            Quality::Medium => "Médio",
            Quality::High => "Alto",
            Quality::Ultra => "Ultra",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Quality::Minimum => "minimo",
            Quality::Medium => "medio",
            Quality::High => "alto",
            Quality::Ultra => "ultra",
        }
    }

    pub fn preset(self) -> QualityPreset {
        let (whisper_model, separate, summary, ram, threads, vram) = match self {
            Quality::Minimum => {
                ("base.en", false, "abaixa música e efeitos na fala, sem tirar a voz; leva até 1,3x a duração", 2.0, 2, None)
            }
            Quality::Medium => {
                ("small", true, "tira a voz original e mantém música e efeitos; leva até 4x a duração", 3.5, 2, None)
            }
            Quality::High => {
                ("medium", true, "entende melhor falas difíceis, mantendo o fundo; leva até 7x a duração", 5.0, 6, None)
            }
            Quality::Ultra => (
                "large-v3-turbo-q5_0",
                true,
                "o melhor entendimento das falas; precisa de placa de vídeo dedicada",
                5.0,
                4,
                Some(4.0),
            ),
        };
        QualityPreset {
            quality: self,
            label: self.label().into(),
            whisper_model: whisper_model.into(),
            separate,
            summary: summary.into(),
            min_free_ram_gb: ram,
            min_threads: threads,
            min_vram_gb: vram,
        }
    }

    /// `Ok` se a máquina aguenta o nível; senão, o motivo em uma frase.
    pub fn fits(self, b: &Backend) -> Result<(), String> {
        let p = self.preset();
        if let Some(need) = p.min_vram_gb {
            let dedicated = b.gpu_device().is_some() && !b.gpu_integrated;
            let vram = b.gpu_vram_mb.map(|m| m as f64 / 1024.0).unwrap_or(0.0);
            if !dedicated {
                return Err(format!("precisa de placa de vídeo dedicada com {need:.0} GB"));
            }
            if vram < need {
                return Err(format!("precisa de {need:.0} GB de memória de vídeo; a placa tem {vram:.0} GB"));
            }
        }
        if b.cpu_threads < p.min_threads {
            return Err(format!("precisa de {} núcleos; há {}", p.min_threads, b.cpu_threads));
        }
        // RAM desconhecida não reprova: o ajuste de modelo à RAM ainda protege.
        if let Some(free) = b.ram_free_mb.map(|m| m as f64 / 1024.0) {
            if free < p.min_free_ram_gb {
                return Err(format!("precisa de {:.1} GB de memória livre; há {free:.1} GB", p.min_free_ram_gb));
            }
        }
        Ok(())
    }

    /// Aplica o nível às escolhas de engine. O que o usuário pediu à mão
    /// (`keep_whisper`, `keep_separate`) fica como ele pediu.
    pub fn apply(self, choice: &mut EngineChoice, keep_whisper: bool, keep_separate: bool) {
        let p = self.preset();
        if !keep_whisper {
            choice.whisper_model = p.whisper_model;
        }
        if !keep_separate {
            choice.separate = p.separate;
        }
    }
}

impl std::str::FromStr for Quality {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_lowercase().as_str() {
            "minimo" | "mínimo" | "minimum" | "min" | "baixo" | "low" => Ok(Quality::Minimum),
            "medio" | "médio" | "medium" => Ok(Quality::Medium),
            "alto" | "high" => Ok(Quality::High),
            "ultra" | "maximo" | "máximo" => Ok(Quality::Ultra),
            other => Err(format!("qualidade desconhecida: '{other}' (use auto, minimo, medio, alto ou ultra)")),
        }
    }
}

/// O nível mais alto que a máquina aguenta agora.
pub fn recommend_quality(b: &Backend) -> Recommendation<Quality> {
    let best = Quality::ALL.iter().rev().copied().find(|q| q.fits(b).is_ok()).unwrap_or(Quality::Minimum);
    let next = Quality::ALL.iter().copied().find(|q| *q > best);
    let reason = match next.map(|n| (n, n.fits(b))) {
        Some((n, Err(why))) => format!("o nível {} {why}", n.label()),
        _ if best == Quality::Minimum && Quality::Minimum.fits(b).is_err() => {
            "a máquina está abaixo do mínimo: vai funcionar devagar".to_string()
        }
        _ => "a máquina aguenta o nível mais alto".to_string(),
    };
    Recommendation { value: best, reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dub_core::{Device, GpuKind};

    fn cpu(threads: usize, free_mb: u64) -> Backend {
        let mut b = Backend::cpu_only();
        b.cpu_threads = threads;
        b.ram_free_mb = Some(free_mb);
        b
    }

    #[test]
    fn the_machine_gets_the_highest_level_it_can_run() {
        // Notebook apertado: 2,5 GB livres.
        assert_eq!(recommend_quality(&cpu(4, 2_500)).value, Quality::Minimum);
        // Dois núcleos e RAM folgada (a máquina dos testes): Médio.
        let r = recommend_quality(&cpu(2, 6_500));
        assert_eq!(r.value, Quality::Medium);
        assert!(r.reason.contains("Alto") && r.reason.contains("núcleos"), "{}", r.reason);
        // Oito núcleos, sem placa de vídeo dedicada: Alto, e o motivo diz o que falta para o Ultra.
        let r = recommend_quality(&cpu(8, 8_000));
        assert_eq!(r.value, Quality::High);
        assert!(r.reason.contains("placa de vídeo dedicada"), "{}", r.reason);
    }

    #[test]
    fn ultra_needs_a_dedicated_gpu_not_an_integrated_one() {
        let mut b = cpu(8, 12_000);
        b.available.push(Device::Vulkan);
        b.gpu_kind = GpuKind::Intel;
        b.gpu_integrated = true;
        b.gpu_vram_mb = Some(8_000);
        assert_eq!(recommend_quality(&b).value, Quality::High);
        b.gpu_kind = GpuKind::Nvidia;
        b.gpu_integrated = false;
        assert_eq!(recommend_quality(&b).value, Quality::Ultra);
        b.gpu_vram_mb = Some(2_000);
        assert_eq!(recommend_quality(&b).value, Quality::High);
    }

    #[test]
    fn a_level_only_changes_what_the_user_did_not_choose() {
        let mut c = EngineChoice::default();
        Quality::Minimum.apply(&mut c, false, false);
        assert_eq!((c.whisper_model.as_str(), c.separate), ("base.en", false));
        let mut c = EngineChoice { whisper_model: "medium".into(), ..Default::default() };
        Quality::Minimum.apply(&mut c, true, false);
        assert_eq!((c.whisper_model.as_str(), c.separate), ("medium", false));
        assert_eq!("Médio".parse::<Quality>().unwrap(), Quality::Medium);
        assert!("epico".parse::<Quality>().is_err());
    }

    #[test]
    fn summaries_and_block_reasons_stay_plain_and_short() {
        let forbidden = ["transcrição", "separação", "preset", "gpu", "vram", "threads", "pipeline"];
        for q in Quality::ALL {
            let s = q.preset().summary;
            assert!(s.chars().count() <= 80, "{:?} ({} chars): {s}", q, s.chars().count());
            let lower = s.to_lowercase();
            for word in forbidden {
                assert!(!lower.contains(word), "{:?} contém '{word}': {s}", q);
            }
        }
        let mut low_vram = cpu(8, 12_000);
        low_vram.available.push(Device::Vulkan);
        low_vram.gpu_kind = GpuKind::Nvidia;
        low_vram.gpu_integrated = false;
        low_vram.gpu_vram_mb = Some(2_000);
        let reasons = [
            Quality::Ultra.fits(&cpu(8, 12_000)).unwrap_err(),
            Quality::Ultra.fits(&low_vram).unwrap_err(),
            Quality::High.fits(&cpu(2, 12_000)).unwrap_err(),
            Quality::Medium.fits(&cpu(8, 2_000)).unwrap_err(),
        ];
        for r in reasons {
            let lower = r.to_lowercase();
            for word in forbidden {
                assert!(!lower.contains(word), "motivo contém '{word}': {r}");
            }
        }
    }
}
