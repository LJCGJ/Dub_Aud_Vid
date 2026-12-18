//! Modelos necessários para cada nível de qualidade.

use crate::Quality;
use dub_core::paths::ModelKind;
use dub_models::ModelEntry;

pub fn models_for(q: Quality) -> Result<Vec<ModelEntry>, String> {
    let preset = q.preset();
    let entries: Vec<_> = dub_models::catalog()
        .into_iter()
        .filter(|m| match m.kind {
            ModelKind::Whisper => m.name == preset.whisper_model,
            ModelKind::Separate => preset.separate && m.default,
            // Inclui a identificação de falantes, ligada por padrão em todos os níveis.
            _ => m.default,
        })
        .collect();
    if !entries.iter().any(|m| m.kind == ModelKind::Whisper) {
        return Err(format!("o modelo de transcrição '{}' do nível {} não está no catálogo", preset.whisper_model, q.label()));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_nivel_tem_seu_whisper_e_os_modelos_necessarios() {
        for q in Quality::ALL {
            let models = models_for(q).unwrap();
            let preset = q.preset();
            let whisper: Vec<_> = models.iter().filter(|m| m.kind == ModelKind::Whisper).map(|m| m.name.as_str()).collect();
            assert_eq!(whisper, vec![preset.whisper_model.as_str()], "{}", q.label());
            assert_eq!(models.iter().any(|m| m.kind == ModelKind::Separate), q != Quality::Minimum);
            for m in dub_models::defaults().into_iter().filter(|m| m.kind != ModelKind::Whisper && m.kind != ModelKind::Separate)
            {
                assert!(models.iter().any(|entry| entry.name == m.name), "{}: {}", q.label(), m.name);
            }
        }
    }
}
