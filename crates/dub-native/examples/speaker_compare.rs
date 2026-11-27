//! Compara a impressão de voz de vários WAVs: imprime a semelhança de cada um
//! com a média do conjunto. Serve para conferir se uma dublagem soa como uma
//! pessoa só.
//! `cargo run -p dub-native --example speaker_compare -- a.wav b.wav ...`
fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let d = dub_native::SpeakerDiarizer::load(dub_native::speaker::DEFAULT_MODEL, dub_core::Device::Cpu, 4).expect("load");
    let mut embs = Vec::new();
    for f in &files {
        let a = dub_core::AudioBuffer::read_wav(f).expect("wav").resampled(16_000);
        embs.push(d.embed(&a.samples).expect("embed"));
    }
    let dim = embs.iter().flatten().next().map(|e| e.len()).unwrap_or(0);
    let mut mean = vec![0f32; dim];
    for e in embs.iter().flatten() {
        for (m, v) in mean.iter_mut().zip(e) {
            *m += v;
        }
    }
    let n = mean.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    mean.iter_mut().for_each(|v| *v /= n);
    for (f, e) in files.iter().zip(&embs) {
        match e {
            Some(e) => println!("{:.3}  {}", e.iter().zip(&mean).map(|(a, b)| a * b).sum::<f32>(), f),
            None => println!("curto  {f}"),
        }
    }
    println!("--- pares vizinhos");
    for i in 1..embs.len() {
        if let (Some(a), Some(b)) = (&embs[i - 1], &embs[i]) {
            println!("{:.3}  {} x {}", a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>(), i, i + 1);
        }
    }
}
