//! Diagnóstico da transcrição: compara o que o whisper devolve com o áudio
//! inteiro e com o áudio sem silêncios (o que o Dub de fato envia).
//! `cargo run -p dub-native --example whisper_diag -- <modelo> voz_16k.wav [inicio fim]`
//! Imprime contagens de palavras por janela de tempo, não o texto.
fn words(t: &str) -> usize {
    t.split_whitespace().count()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w = dub_native::WhisperTranscriber::load_with_backend(&a[1], dub_core::Device::Cpu, 2, None).expect("load");
    let mut x = dub_core::AudioBuffer::read_wav(&a[2]).expect("wav").resampled(16_000).samples;
    let mut offset = 0.0;
    if a.len() >= 5 {
        let (s, e): (f64, f64) = (a[3].parse().unwrap(), a[4].parse().unwrap());
        x = x[(s * 16000.0) as usize..((e * 16000.0) as usize).min(x.len())].to_vec();
        offset = s;
    }
    let en = dub_core::Lang::en();
    let show = |label: &str, segs: &[(f64, f64, String)]| {
        // DUB_DIAG_OUT=arquivo grava o texto (início, fim, texto) para comparar depois.
        if let Ok(out) = std::env::var("DUB_DIAG_OUT") {
            let rows: Vec<String> = segs.iter().map(|s| format!("{:.2}\t{:.2}\t{}", s.0 + offset, s.1 + offset, s.2)).collect();
            std::fs::write(out, rows.join("\n")).expect("gravar");
        }
        let total: usize = segs.iter().map(|s| words(&s.2)).sum();
        println!("== {label}: {} segmentos, {total} palavras", segs.len());
        for s in segs {
            println!("   {:6.1}-{:6.1}  {:3} palavras", s.0 + offset, s.1 + offset, words(&s.2));
        }
    };
    // DUB_DIAG=dub | inteiro | condensado | (vazio: inteiro e condensado)
    let mode = std::env::var("DUB_DIAG").unwrap_or_default();
    if mode == "dub" {
        // O caminho que a dublagem usa de verdade.
        let t = std::time::Instant::now();
        let tmp = std::env::temp_dir().join(format!("whisper_diag_{}.wav", std::process::id()));
        dub_core::AudioBuffer::new(16_000, x.clone()).write_wav(&tmp).expect("wav");
        let segs = dub_core::Transcriber::transcribe(&w, &tmp, Some(&en)).expect("transcribe");
        let _ = std::fs::remove_file(&tmp);
        let rows: Vec<_> = segs.into_iter().map(|s| (s.start, s.end, s.source_text)).collect();
        show("transcrição do Dub", &rows);
        for (a, b) in dub_core::Transcriber::unrecognized(&w) {
            println!("   ⚠ voz sem texto: {:.1}-{:.1}", a + offset, b + offset);
        }
        println!("   tempo: {:.0}s", t.elapsed().as_secs_f32());
        return;
    }
    if mode != "condensado" {
        let t = std::time::Instant::now();
        let full: Vec<_> = w.transcribe_raw(&x, Some(&en)).expect("raw").into_iter().map(|s| (s.start, s.end, s.text)).collect();
        show("áudio inteiro", &full);
        println!("   tempo: {:.0}s", t.elapsed().as_secs_f32());
    }
    if mode == "inteiro" {
        return;
    }
    let t = std::time::Instant::now();
    match dub_native::whisper::condense(&x) {
        Some((c, pieces)) => {
            println!(
                "-- sem silêncios: {:.1}s de {:.1}s em {} pedaços",
                c.len() as f64 / 16000.0,
                x.len() as f64 / 16000.0,
                pieces.len()
            );
            let to_orig = |t: f64| {
                let mut last = pieces[0];
                for p in &pieces {
                    if p.0 <= t {
                        last = *p;
                    }
                }
                last.1 + (t - last.0).clamp(0.0, last.2)
            };
            let cond: Vec<_> = w
                .transcribe_raw(&c, Some(&en))
                .expect("raw")
                .into_iter()
                .map(|s| (to_orig(s.start), to_orig(s.end), s.text))
                .collect();
            show("sem silêncios (o que o Dub envia)", &cond);
            println!("   tempo: {:.0}s", t.elapsed().as_secs_f32());
        }
        None => println!("-- sem silêncios: áudio segue inteiro"),
    }
}
