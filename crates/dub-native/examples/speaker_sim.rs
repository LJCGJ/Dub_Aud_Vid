//! Semelhança de voz de vários WAVs com uma voz de referência (cosseno das
//! impressões de voz, 1,0 = idêntica). Serve para medir se uma dublagem se
//! parece com a voz original.
//! `cargo run -p dub-native --example speaker_sim -- referencia.wav a.wav b.wav ...`
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let d = dub_native::SpeakerDiarizer::load(dub_native::speaker::DEFAULT_MODEL, dub_core::Device::Cpu, 2).expect("load");
    let emb = |f: &str| d.embed(&dub_core::AudioBuffer::read_wav(f).expect("wav").resampled(16_000).samples).expect("embed");
    let r = emb(&a[0]).expect("referência curta demais");
    for f in &a[1..] {
        match emb(f) {
            Some(e) => println!("{:.3}\t{f}", e.iter().zip(&r).map(|(x, y)| x * y).sum::<f32>()),
            None => println!("curto\t{f}"),
        }
    }
}
