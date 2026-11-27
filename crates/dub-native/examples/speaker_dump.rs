//! Imprime a impressão de voz de cada trecho de um SRT, uma linha JSON por
//! trecho (`start`, `end`, `emb`). Serve para calibrar os limites de confiança
//! da identificação de falantes com gravações reais.
//! `cargo run -p dub-native --example speaker_dump -- voz_16k.wav trechos.srt`
fn secs(t: &str) -> f64 {
    let t = t.trim().replace(',', ".");
    let p: Vec<f64> = t.split(':').filter_map(|x| x.parse().ok()).collect();
    p[0] * 3600.0 + p[1] * 60.0 + p[2]
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = dub_native::SpeakerDiarizer::load(dub_native::speaker::DEFAULT_MODEL, dub_core::Device::Cpu, 4).expect("load");
    let voice = dub_core::AudioBuffer::read_wav(&a[1]).expect("wav").resampled(16_000);
    for line in std::fs::read_to_string(&a[2]).expect("srt").lines() {
        let Some((s, e)) = line.split_once("-->") else { continue };
        let (s, e) = (secs(s), secs(e));
        let piece = voice.slice_seconds(s, e);
        if let Some(emb) = d.embed(&piece.samples).expect("embed") {
            let v: Vec<String> = emb.iter().map(|x| format!("{x:.5}")).collect();
            println!("{{\"start\":{s:.2},\"end\":{e:.2},\"emb\":[{}]}}", v.join(","));
        }
    }
}
