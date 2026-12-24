//! Transcreve um WAV (mono, 16 kHz) e grava as falas e as palavras
//! cronometradas em JSON, para medir o casamento com a legenda da tela.
//! `cargo run -p dub-native --example whisper_words -- modelo audio.wav saida.json [idioma]`
use dub_core::Transcriber;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w = dub_native::WhisperTranscriber::load_with_backend(&a[1], dub_core::Device::Cpu, 2, None).expect("modelo");
    let segments = w
        .transcribe(
            std::path::Path::new(&a[2]),
            Some(&if a.get(4).is_some_and(|l| l.starts_with("pt")) { dub_core::Lang::pt_br() } else { dub_core::Lang::en() }),
        )
        .expect("transcrição");
    let out = serde_json::json!({ "segments": segments, "words": w.words() });
    std::fs::write(&a[3], serde_json::to_string_pretty(&out).expect("json")).expect("gravar");
    eprintln!("{} falas, {} palavras", segments.len(), w.words().len());
}
