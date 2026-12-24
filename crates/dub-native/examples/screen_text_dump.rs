//! Lê a legenda da tela de quadros crus (RGB24) vindos da entrada padrão e
//! imprime o que mudou, com o horário. Serve para medir o leitor num vídeo:
//!
//! ```text
//! ffmpeg -v error -i video.mp4 -vf "fps=2.5,crop=iw*0.8:ih*0.14:iw*0.1:ih*0.835,scale=-2:224" \
//!   -f rawvideo -pix_fmt rgb24 - | cargo run --release -p dub-native --example screen_text_dump -- LARGURA 2.5
//! ```
use dub_native::screen_text::{ink_signature, same_ink, Rgb, TextReader, BAND_HEIGHT, DEFAULT_MODEL};
use std::io::Read;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let width: usize = a.first().and_then(|v| v.parse().ok()).expect("uso: screen_text_dump LARGURA [QUADROS_POR_SEGUNDO]");
    let fps: f64 = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(2.5);
    let model = std::env::var("DUB_SCREEN_TEXT_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_string());
    let reader = TextReader::load(&model, 2).expect("modelo");
    let mut stdin = std::io::stdin().lock();
    let mut buf = vec![0u8; width * BAND_HEIGHT * 3];
    let (mut n, mut reads) = (0usize, 0usize);
    let mut last_sig: Option<Vec<u16>> = None;
    let mut last_text = String::new();
    let start = std::time::Instant::now();
    while stdin.read_exact(&mut buf).is_ok() {
        let band = Rgb::new(width, BAND_HEIGHT, buf.clone()).expect("quadro");
        let sig = ink_signature(&band);
        if !last_sig.as_ref().is_some_and(|s| same_ink(s, &sig)) {
            let lines = reader.read_band(&band).expect("leitura");
            reads += lines.len();
            let text = lines
                .iter()
                .map(|r| format!("{} ({:.2} c{} h{:?})", r.text, r.confidence, r.brightness, r.hue))
                .collect::<Vec<_>>()
                .join(" || ");
            if text != last_text {
                println!("{:6.1}  {}", n as f64 / fps, if text.is_empty() { "—" } else { &text });
                last_text = text;
            }
            last_sig = Some(sig);
        }
        n += 1;
    }
    eprintln!("{n} quadros, {reads} linhas lidas, {:.1}s", start.elapsed().as_secs_f64());
}
