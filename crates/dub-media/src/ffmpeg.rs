use dub_core::{DubError, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::debug;

/// Aviso gravado nos metadados de todo vídeo dublado. Não é uma marca-d'água:
/// some se o vídeo for recodificado por outro programa ou enviado a um site
/// que descarta metadados.
pub const AI_NOTICE: &str =
    "Dublagem gerada por inteligência artificial com o Dub (github.com/LJCGJ/Dub_Aud_Vid). As vozes são sintéticas.";
/// Nome da faixa de áudio dublada.
pub const AI_TRACK_TITLE: &str = "Dublado (voz gerada por IA)";

/// Wrapper fino sobre os binários `ffmpeg` e `ffprobe`.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub duration: f64,
    pub has_video: bool,
    pub audio_streams: usize,
    pub sample_rate: Option<u32>,
    /// Largura e altura do vídeo, em pixels.
    pub video_size: Option<(u32, u32)>,
}

/// Uma parte retangular do quadro, em frações (0 a 1) da largura e da altura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Deserialize)]
struct ProbeOut {
    streams: Vec<ProbeStream>,
    format: ProbeFormat,
}
#[derive(Deserialize)]
struct ProbeStream {
    codec_type: String,
    sample_rate: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}
#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

impl Ffmpeg {
    /// Localiza os binários no PATH (ou em `FFMPEG_DIR`, se definido).
    pub fn locate() -> Result<Self> {
        let find = |name: &str| -> Result<PathBuf> {
            // Pastas explícitas primeiro (bundle do app ou configuração do usuário).
            for var in ["FFMPEG_DIR", "DUB_TOOLS_DIR"] {
                if let Ok(dir) = std::env::var(var) {
                    let p = Path::new(&dir).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
                    if p.exists() {
                        return Ok(p);
                    }
                }
            }
            // Ao lado do executável.
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    let p = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
                    if p.exists() {
                        return Ok(p);
                    }
                }
            }
            which::which(name).map_err(|_| DubError::ToolMissing(name.to_string()))
        };
        Ok(Self { ffmpeg: find("ffmpeg")?, ffprobe: find("ffprobe")? })
    }

    /// Trecho mono para escuta e medição na mesma escala nas duas faixas.
    pub fn comparison_pcm(&self, input: &Path, track: u8, start: f64, duration: f64) -> Result<Vec<u8>> {
        self.clip_pcm(input, track, start, duration, false)
    }

    /// Preserva os canais e usa a taxa nativa do MDX-Net antes da separação.
    pub fn comparison_stereo(&self, input: &Path, track: u8, start: f64, duration: f64) -> Result<Vec<u8>> {
        self.clip_pcm(input, track, start, duration, true)
    }

    /// Trecho mono mais longo que se pode pedir. A aba "Comparar áudio" usa
    /// até 15 s; o modo Manual precisa ouvir uma frase inteira, que pode
    /// estar partida em duas falas com uma pausa no meio.
    pub const MAX_MONO_CLIP_SECS: f64 = 60.0;

    fn clip_pcm(&self, input: &Path, track: u8, start: f64, duration: f64, stereo: bool) -> Result<Vec<u8>> {
        if !input.is_file()
            || track > 1
            || !start.is_finite()
            || start < 0.0
            || !(0.05..=if stereo { 15.0 } else { Self::MAX_MONO_CLIP_SECS }).contains(&duration)
        {
            return Err(DubError::Media("Confira o arquivo, a faixa e o intervalo escolhido.".into()));
        }
        let mut cmd = Command::new(&self.ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd
            .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file", "-ss"])
            .arg(format!("{start:.6}"))
            .arg("-i")
            .arg(input)
            .arg("-map")
            .arg(format!("0:a:{track}"))
            .arg("-t")
            .arg(format!("{duration:.6}"))
            .args(if stereo { ["-ac", "2", "-ar", "44100"] } else { ["-ac", "1", "-ar", "48000"] })
            .args(["-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"])
            .output()?;
        if !out.status.success() {
            return Err(DubError::Media("Não foi possível ler a faixa. Confira o arquivo e o número da faixa.".into()));
        }
        if out.stdout.is_empty() {
            return Err(DubError::Media("Sem áudio neste intervalo. Tente um início anterior.".into()));
        }
        Ok(out.stdout)
    }

    pub fn probe(&self, input: &Path) -> Result<MediaInfo> {
        let out = Command::new(&self.ffprobe)
            .args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"])
            .arg(input)
            .output()?;
        if !out.status.success() {
            return Err(DubError::Media(String::from_utf8_lossy(&out.stderr).trim().to_string()));
        }
        let p: ProbeOut = serde_json::from_slice(&out.stdout)?;
        let audio: Vec<_> = p.streams.iter().filter(|s| s.codec_type == "audio").collect();
        Ok(MediaInfo {
            duration: p.format.duration.and_then(|d| d.parse().ok()).unwrap_or(0.0),
            has_video: p.streams.iter().any(|s| s.codec_type == "video"),
            audio_streams: audio.len(),
            sample_rate: audio.first().and_then(|s| s.sample_rate.as_ref()).and_then(|r| r.parse().ok()),
            video_size: p.streams.iter().find(|s| s.codec_type == "video").and_then(|s| Some((s.width?, s.height?))),
        })
    }

    /// Entrega a `on_frame` uma parte de cada quadro do vídeo, já na escala
    /// `out_w` x `out_h`, em RGB (3 bytes por pixel), a `fps` quadros por
    /// segundo. `on_frame` recebe o número do quadro (a partir de 0) e os
    /// bytes; devolver `false` para de ler. Devolve quantos quadros leu.
    #[allow(clippy::too_many_arguments)]
    pub fn region_frames(
        &self,
        input: &Path,
        region: Region,
        out_w: usize,
        out_h: usize,
        fps: f64,
        start: f64,
        duration: Option<f64>,
        mut on_frame: impl FnMut(usize, &[u8]) -> Result<bool>,
    ) -> Result<usize> {
        use std::io::Read;
        let mut cmd = Command::new(&self.ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args(["-nostdin", "-v", "error", "-protocol_whitelist", "file", "-ss"])
            .arg(format!("{start:.3}"))
            .arg("-i")
            .arg(input);
        if let Some(d) = duration {
            cmd.arg("-t").arg(format!("{d:.3}"));
        }
        let filter = format!(
            "fps={fps},crop=iw*{:.4}:ih*{:.4}:iw*{:.4}:ih*{:.4},scale={out_w}:{out_h}",
            region.w, region.h, region.x, region.y
        );
        let mut child = cmd
            .args(["-map", "0:v:0", "-an", "-vf", &filter, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let mut out = child.stdout.take().ok_or_else(|| DubError::Media("o ffmpeg não abriu a saída".into()))?;
        let mut buf = vec![0u8; out_w * out_h * 3];
        let mut n = 0usize;
        let result = loop {
            if out.read_exact(&mut buf).is_err() {
                break Ok(());
            }
            match on_frame(n, &buf) {
                Ok(true) => n += 1,
                Ok(false) => {
                    n += 1;
                    let _ = child.kill();
                    break Ok(());
                }
                Err(e) => {
                    let _ = child.kill();
                    break Err(e);
                }
            }
        };
        drop(out);
        let _ = child.wait();
        result?;
        if n == 0 {
            return Err(DubError::Media("Não foi possível ler a imagem do vídeo.".into()));
        }
        Ok(n)
    }

    /// Extrai o áudio como WAV mono PCM 16-bit no sample rate pedido
    /// (16 kHz é o que whisper/pyannote esperam).
    /// Extrai o áudio estéreo (para separação voz/instrumental e mixagem).
    pub fn extract_audio_stereo(&self, input: &Path, output: &Path, sample_rate: u32) -> Result<()> {
        self.run(&[
            "-y",
            "-i",
            &input.to_string_lossy(),
            "-vn",
            "-ac",
            "2",
            "-ar",
            &sample_rate.to_string(),
            "-c:a",
            "pcm_s16le",
            &output.to_string_lossy(),
        ])
    }

    pub fn extract_audio(&self, input: &Path, output: &Path, sample_rate: u32) -> Result<()> {
        self.run(&[
            "-y",
            "-i",
            &input.to_string_lossy(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            &sample_rate.to_string(),
            "-c:a",
            "pcm_s16le",
            &output.to_string_lossy(),
        ])
    }

    /// Converte qualquer WAV para outro sample rate/canais (mantém PCM 16-bit).
    pub fn resample(&self, input: &Path, output: &Path, sample_rate: u32, channels: u8) -> Result<()> {
        self.run(&[
            "-y",
            "-i",
            &input.to_string_lossy(),
            "-ac",
            &channels.to_string(),
            "-ar",
            &sample_rate.to_string(),
            "-c:a",
            "pcm_s16le",
            &output.to_string_lossy(),
        ])
    }

    /// Altera a velocidade preservando o tom (filtro `atempo`). O filtro aceita
    /// 0.5..100 por estágio; encadeamos se precisar de valores fora de 0.5..2.0.
    pub fn atempo(&self, input: &Path, output: &Path, speed: f32) -> Result<()> {
        let filter = atempo_chain(speed);
        self.run(&["-y", "-i", &input.to_string_lossy(), "-filter:a", &filter, "-c:a", "pcm_s16le", &output.to_string_lossy()])
    }

    /// Junta a trilha dublada ao vídeo original. Mantém o áudio original como
    /// segunda faixa (`keep_original`) para o espectador poder alternar, como no
    /// YouTube. Vídeo é copiado sem recodificar.
    pub fn remux(&self, video: &Path, dubbed_audio: &Path, output: &Path, keep_original: bool, lang_tag: &str) -> Result<()> {
        let v = video.to_string_lossy().to_string();
        let a = dubbed_audio.to_string_lossy().to_string();
        let o = output.to_string_lossy().to_string();
        let mut args: Vec<String> = vec!["-y".into(), "-i".into(), v, "-i".into(), a];
        args.extend(["-map", "0:v:0", "-map", "1:a:0"].iter().map(|s| s.to_string()));
        if keep_original {
            args.extend(["-map", "0:a:0?"].iter().map(|s| s.to_string()));
        }
        args.extend(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k"].iter().map(|s| s.to_string()));
        args.extend([
            "-metadata:s:a:0".to_string(),
            format!("language={}", lang_tag),
            "-metadata:s:a:0".to_string(),
            format!("title={AI_TRACK_TITLE}"),
            // O MP4 não guarda `title` de faixa; o nome que os players
            // mostram vem de `handler_name`. O MKV usa `title`.
            "-metadata:s:a:0".to_string(),
            format!("handler_name={AI_TRACK_TITLE}"),
            "-disposition:a:0".to_string(),
            "default".to_string(),
            // Etiqueta de IA no arquivo: quem abrir as propriedades do vídeo
            // (ou a lista de faixas de áudio) vê que a voz é sintética.
            "-metadata".to_string(),
            format!("comment={AI_NOTICE}"),
            "-metadata".to_string(),
            format!("description={AI_NOTICE}"),
        ]);
        if keep_original {
            args.extend([
                "-metadata:s:a:1".to_string(),
                "title=Original".to_string(),
                "-metadata:s:a:1".to_string(),
                "handler_name=Original".to_string(),
                "-disposition:a:1".to_string(),
                "0".to_string(),
            ]);
        }
        args.extend(["-shortest".to_string(), o]);
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        self.run(&refs)
    }

    /// Grava a trilha dublada como arquivo de áudio, para quando a origem é
    /// só áudio (uma música, um podcast). O formato sai da extensão: mp3, m4a,
    /// ogg, flac ou wav. Leva o mesmo aviso de IA dos vídeos.
    pub fn export_audio(&self, dubbed_audio: &Path, output: &Path, lang_tag: &str) -> Result<()> {
        let ext = output.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let codec: &[&str] = match ext.as_str() {
            "mp3" => &["-c:a", "libmp3lame", "-b:a", "192k", "-id3v2_version", "3"],
            "m4a" | "aac" | "mp4" => &["-c:a", "aac", "-b:a", "192k"],
            "ogg" | "oga" => &["-c:a", "libvorbis", "-q:a", "5"],
            "flac" => &["-c:a", "flac"],
            "wav" => &["-c:a", "pcm_s16le"],
            other => {
                return Err(DubError::Media(format!("formato de áudio não suportado: .{other} (use mp3, m4a, ogg, flac ou wav)")))
            }
        };
        let (i, o) = (dubbed_audio.to_string_lossy().to_string(), output.to_string_lossy().to_string());
        let (comment, lang) = (format!("comment={AI_NOTICE}"), format!("language={lang_tag}"));
        let mut args: Vec<&str> = vec!["-y", "-i", &i, "-vn"];
        args.extend_from_slice(codec);
        args.extend_from_slice(&["-metadata", &comment, "-metadata", &lang, &o]);
        self.run(&args)
    }

    /// Embute o SRT como legenda (soft subtitle) num MP4/MKV já remuxado.
    pub fn add_subtitles(&self, video: &Path, srt: &Path, output: &Path, lang_tag: &str) -> Result<()> {
        let codec = if output.extension().map(|e| e == "mkv").unwrap_or(false) { "srt" } else { "mov_text" };
        self.run(&[
            "-y",
            "-i",
            &video.to_string_lossy(),
            "-i",
            &srt.to_string_lossy(),
            "-map",
            "0",
            "-map",
            "1",
            "-c",
            "copy",
            "-c:s",
            codec,
            "-metadata:s:s:0",
            &format!("language={lang_tag}"),
            // O aviso de IA vem do vídeo de entrada; repetido aqui para não
            // depender de o ffmpeg copiar os metadados globais.
            "-metadata",
            &format!("comment={AI_NOTICE}"),
            "-metadata",
            &format!("description={AI_NOTICE}"),
            &output.to_string_lossy(),
        ])
    }

    /// Guarda um WAV PCM como FLAC: sem perda, perto de metade do tamanho.
    pub fn to_flac(&self, input: &Path, output: &Path) -> Result<()> {
        self.run(&["-y", "-i", &input.to_string_lossy(), "-map_metadata", "-1", "-c:a", "flac", &output.to_string_lossy()])
    }

    /// Devolve o WAV PCM 16-bit de um FLAC gravado por [`to_flac`](Self::to_flac).
    pub fn from_flac(&self, input: &Path, output: &Path) -> Result<()> {
        self.run(&["-y", "-i", &input.to_string_lossy(), "-map_metadata", "-1", "-c:a", "pcm_s16le", &output.to_string_lossy()])
    }

    /// Impressão digital das amostras de um áudio, qualquer que seja o
    /// formato do arquivo: dois arquivos com o mesmo som têm a mesma.
    pub fn pcm_md5(&self, input: &Path) -> Result<String> {
        let mut cmd = Command::new(&self.ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(input)
            .args(["-map", "0:a:0", "-c:a", "pcm_s16le", "-f", "md5", "-"])
            .output()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if out.status.success() && text.starts_with("MD5=") {
            Ok(text)
        } else {
            Err(DubError::Media(String::from_utf8_lossy(&out.stderr).trim().to_string()))
        }
    }

    fn run(&self, args: &[&str]) -> Result<()> {
        debug!(?args, "ffmpeg");
        let out = Command::new(&self.ffmpeg).args(["-hide_banner", "-loglevel", "error"]).args(args).output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(DubError::Media(String::from_utf8_lossy(&out.stderr).trim().to_string()))
        }
    }
}

/// Monta a cadeia de `atempo` para qualquer fator (cada estágio em 0.5..2.0).
pub fn atempo_chain(speed: f32) -> String {
    let mut remaining = speed.max(0.01);
    let mut parts = Vec::new();
    while remaining > 2.0 {
        parts.push("atempo=2.0".to_string());
        remaining /= 2.0;
    }
    while remaining < 0.5 {
        parts.push("atempo=0.5".to_string());
        remaining /= 0.5;
    }
    parts.push(format!("atempo={remaining:.4}"));
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O vídeo dublado sai com o aviso de IA nos metadados e no nome da
    /// faixa, e o aviso continua lá depois de embutir a legenda.
    #[test]
    fn dubbed_video_carries_the_ai_notice() {
        let Ok(ff) = Ffmpeg::locate() else { return };
        let dir = std::env::temp_dir().join(format!("dub-ai-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (video, audio, srt) = (dir.join("in.mp4"), dir.join("dub.wav"), dir.join("dub.srt"));
        let src = "color=c=black:s=64x64:d=1";
        ff.run(&["-y", "-f", "lavfi", "-i", src, "-f", "lavfi", "-i", "sine=d=1", "-shortest", &video.to_string_lossy()])
            .unwrap();
        ff.run(&["-y", "-f", "lavfi", "-i", "sine=f=220:d=1", &audio.to_string_lossy()]).unwrap();
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:00,900\nOlá.\n").unwrap();
        let (muxed, done) = (dir.join("muxed.mp4"), dir.join("done.mp4"));
        ff.remux(&video, &audio, &muxed, true, "por").unwrap();
        ff.add_subtitles(&muxed, &srt, &done, "por").unwrap();
        for f in [&muxed, &done] {
            let out = Command::new(&ff.ffprobe).args(["-v", "error", "-show_format", "-show_streams"]).arg(f).output().unwrap();
            let tags = String::from_utf8_lossy(&out.stdout).to_string();
            assert!(tags.contains(&format!("TAG:comment={AI_NOTICE}")), "{}: {tags}", f.display());
            assert!(tags.contains(AI_TRACK_TITLE), "{}: {tags}", f.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Origem só de áudio: a dublagem sai como áudio, com o aviso de IA.
    #[test]
    fn dubbed_audio_is_exported_with_the_ai_notice() {
        let Ok(ff) = Ffmpeg::locate() else { return };
        let dir = std::env::temp_dir().join(format!("dub-audio-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("dub.wav");
        ff.run(&["-y", "-f", "lavfi", "-i", "sine=f=220:d=1", "-ac", "2", &wav.to_string_lossy()]).unwrap();
        let pcm = ff.comparison_pcm(&wav, 0, 0.25, 0.5).unwrap();
        assert!(pcm.len().abs_diff(48_000) <= 96);
        let stereo = ff.comparison_stereo(&wav, 0, 0.25, 0.5).unwrap();
        assert!(stereo.len().abs_diff(88_200) <= 192);
        assert!(pcm.iter().any(|&x| x != 0));
        assert!(ff.comparison_pcm(&wav, 1, 0.0, 0.5).is_err());
        // Mono vai até 60 s (o modo Manual ouve frases inteiras); estéreo, 15 s.
        assert!(ff.comparison_pcm(&wav, 0, 0.0, 61.0).is_err());
        assert!(ff.comparison_stereo(&wav, 0, 0.0, 16.0).is_err());
        assert!(ff.comparison_pcm(&wav, 0, 0.0, 16.0).is_ok());
        assert!(ff.comparison_pcm(&wav, 0, 2.0, 0.5).is_err());
        for ext in ["mp3", "m4a", "wav"] {
            let out = dir.join(format!("musica.{ext}"));
            ff.export_audio(&wav, &out, "por").unwrap();
            let info = ff.probe(&out).unwrap();
            assert!(!info.has_video && info.audio_streams == 1 && info.duration > 0.9, "{ext}: {info:?}");
        }
        let tags = Command::new(&ff.ffprobe).args(["-v", "error", "-show_format"]).arg(dir.join("musica.mp3")).output().unwrap();
        assert!(String::from_utf8_lossy(&tags.stdout).contains(AI_NOTICE));
        assert!(ff.export_audio(&wav, &dir.join("musica.xyz"), "por").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atempo_chain_splits() {
        assert_eq!(atempo_chain(1.3), "atempo=1.3000");
        assert_eq!(atempo_chain(3.0), "atempo=2.0,atempo=1.5000");
        assert_eq!(atempo_chain(0.3), "atempo=0.5,atempo=0.6000");
    }
}
