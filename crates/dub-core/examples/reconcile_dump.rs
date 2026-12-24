//! Casa a legenda da tela (JSON de `dub screen-text --json`) com as falas e
//! palavras da transcrição (JSON do exemplo `whisper_words`) e mostra o
//! resultado, para medir num vídeo real.
//! `cargo run -p dub-core --example reconcile_dump -- palavras.json tela.json [ate_segundos]`
use dub_core::screen_subs::{reconcile, ScreenLine, TimedWord};
use dub_core::Segment;

#[derive(serde::Deserialize)]
struct Voice {
    segments: Vec<Segment>,
    words: Vec<TimedWord>,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let v: Voice = serde_json::from_str(&std::fs::read_to_string(&a[1]).expect("palavras")).expect("json");
    let mut lines: Vec<ScreenLine> = serde_json::from_str(&std::fs::read_to_string(&a[2]).expect("tela")).expect("json");
    if let Some(limit) = a.get(3).and_then(|s| s.parse::<f64>().ok()) {
        lines.retain(|l| l.start < limit);
    }
    let r = reconcile(&v.segments, &v.words, &lines);
    for s in &r.segments {
        let who = match &s.screen {
            Some(c) => format!(
                "{}{}{}",
                c.label.clone().unwrap_or_else(|| if c.aside { "(outra)".into() } else { "-".into() }),
                c.hue.map(|h| format!("/{h}")).unwrap_or_default(),
                if c.heard { "" } else { " [sem voz]" }
            ),
            None => "(só voz)".into(),
        };
        println!("{:7.2}–{:<7.2} {:<22} {}", s.start, s.end, who, s.source_text);
    }
    eprintln!(
        "transcrição: {} falas | legenda: {} | resultado: {} (ouvidas {}, sem voz {}, corrigidas {}, só voz {}, avisos fora {})",
        v.segments.len(),
        lines.len(),
        r.segments.len(),
        r.heard,
        r.unheard,
        r.corrected,
        r.voice_only,
        r.dropped
    );
}
