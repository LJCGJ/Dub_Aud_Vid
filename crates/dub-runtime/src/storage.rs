//! Espaço em disco de um projeto: quanto ocupa, o que pode sair e a limpeza.
//!
//! A pasta de um projeto guarda quatro tipos de coisa:
//!
//! - **vídeo dublado** (`Usage::result`): o resultado, que costuma ficar fora
//!   da pasta e só sai quando o usuário pede para apagar tudo;
//! - **necessário para ajustar** (`needed`): o que a redublagem lê e que não
//!   dá para refazer igual — o áudio original, a voz do ator, o fundo, a voz
//!   dublada e as falas já sintetizadas (a síntese não se repete idêntica);
//! - **pode ser refeito** (`rebuildable`): o que a redublagem recria sozinha
//!   ou nunca lê de novo — a mixagem, a voz separada em alta, as falas soltas;
//! - **vídeo baixado** (`download`): só quando o Dub baixou o vídeo para a
//!   pasta. Um vídeo que é arquivo do usuário fica onde estava e nenhuma
//!   limpeza toca nele.
//!
//! "Manter só o necessário" apaga o que pode ser refeito e guarda os WAV
//! necessários em FLAC, que é sem perda: antes de apagar cada WAV, a cópia é
//! conferida amostra por amostra. [`restore`] devolve os WAV quando alguém
//! vai usar o projeto.

use crate::project::{Project, ProjectLock, AUDIO_CACHE_DIR, CHARACTERS_FILE, LOCK_FILE, PROJECT_FILE, SEGMENTS_FILE};
use anyhow::{bail, Context, Result};
use dub_core::pipeline::VOICE_TRACK;
use dub_media::Ffmpeg;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// O que fica depois da limpeza.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Keep {
    /// O necessário para trocar vozes e corrigir falas, compactado.
    Adjust,
    /// Só o vídeo dublado: para ajustar, é dublar de novo.
    Video,
    /// Nada: o vídeo dublado também sai.
    None,
}

impl std::str::FromStr for Keep {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.trim().to_lowercase().as_str() {
            "adjust" | "ajustar" => Ok(Keep::Adjust),
            "video" | "vídeo" => Ok(Keep::Video),
            "none" | "nada" => Ok(Keep::None),
            other => Err(format!("'{other}' não é uma opção: use adjust, video ou none")),
        }
    }
}

/// Quanto um projeto ocupa, em bytes, por tipo de arquivo.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Usage {
    pub dir: PathBuf,
    pub title: String,
    /// Duração do vídeo, pelo fim da última fala.
    pub seconds: f64,
    pub result: u64,
    pub needed: u64,
    pub rebuildable: u64,
    pub download: u64,
    /// Os áudios necessários já estão em FLAC.
    pub compact: bool,
    /// Só o vídeo dublado sobrou: o projeto não abre mais para ajustes.
    pub video_only: bool,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.result + self.needed + self.rebuildable + self.download
    }

    /// Quanto cada limpeza libera. Para [`Keep::Adjust`] é uma estimativa: o
    /// FLAC fica perto de metade do WAV, e o número certo sai da limpeza.
    pub fn frees(&self, keep: Keep) -> u64 {
        match keep {
            Keep::Adjust if self.compact => self.rebuildable,
            Keep::Adjust => self.rebuildable + self.needed / 2,
            Keep::Video => self.needed + self.rebuildable + self.download,
            Keep::None => self.total(),
        }
    }
}

/// Os arquivos de áudio que a redublagem lê, dentro da pasta do projeto.
fn needed_audio(p: &Project) -> Vec<PathBuf> {
    let mut files = vec![p.audio(), p.prepared().voice_path, p.dir.join(VOICE_TRACK)];
    files.extend(p.audio_hq());
    files.extend(p.prepared().background_path);
    files.retain(|f| inside(&p.dir, f));
    files.sort();
    files.dedup();
    files
}

fn inside(dir: &Path, file: &Path) -> bool {
    match (std::path::absolute(dir), std::path::absolute(file)) {
        (Ok(d), Ok(f)) => f.starts_with(d),
        _ => false,
    }
}

fn flac_of(wav: &Path) -> PathBuf {
    wav.with_extension("flac")
}

fn size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.is_dir() {
        std::fs::read_dir(path).map(|d| d.flatten().map(|e| size(&e.path())).sum()).unwrap_or(0)
    } else {
        meta.len()
    }
}

/// Mede a pasta de um projeto. Não muda nada nela.
pub fn measure(dir: &Path) -> Result<Usage> {
    if !Project::exists(dir) {
        return measure_leftover(dir);
    }
    let p = Project::load(dir)?;
    let audio = needed_audio(&p);
    let output = p.meta.output.clone().filter(|o| o.is_file());
    let video = Some(p.video()).filter(|v| inside(dir, v));
    let mut usage = Usage {
        dir: dir.to_path_buf(),
        title: p.meta.title.clone(),
        seconds: p.lines.iter().map(|l| l.segment.end).fold(0.0, f64::max),
        result: output.as_deref().map(size).unwrap_or(0),
        ..Default::default()
    };
    let keep_names = [PROJECT_FILE, CHARACTERS_FILE, SEGMENTS_FILE, LOCK_FILE, AUDIO_CACHE_DIR];
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        let bytes = size(&path);
        let name = entry.file_name().to_string_lossy().to_string();
        if output.as_deref().is_some_and(|o| same(o, &path)) {
            continue; // já contado em `result`
        } else if video.as_deref().is_some_and(|v| same(v, &path)) || is_download(&name) {
            usage.download += bytes;
        } else if audio.iter().any(|a| same(a, &path)) || keep_names.contains(&name.as_str()) || name.ends_with(".srt") {
            usage.needed += bytes;
        } else if audio.iter().any(|a| same(&flac_of(a), &path)) {
            usage.needed += bytes;
            usage.compact = true;
        } else {
            usage.rebuildable += bytes;
        }
    }
    Ok(usage)
}

/// Uma pasta em que a limpeza deixou só o vídeo dublado (ou nada).
fn measure_leftover(dir: &Path) -> Result<Usage> {
    if !dir.is_dir() {
        bail!("{} não é uma pasta de projeto do Dub", dir.display());
    }
    Ok(Usage {
        dir: dir.to_path_buf(),
        title: dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        result: size(dir),
        video_only: true,
        ..Default::default()
    })
}

/// O que o Dub baixa para a pasta: o vídeo e a legenda, com o nome `source`.
fn is_download(name: &str) -> bool {
    name == "source" || name.starts_with("source.")
}

fn same(a: &Path, b: &Path) -> bool {
    match (std::path::absolute(a), std::path::absolute(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Onde fica a lista das pastas de projeto. A CLI cria `dub_work` na pasta
/// em que o comando rodou, então os projetos ficam espalhados pelo disco:
/// sem a lista não há como achá-los todos.
fn registry_path() -> Option<PathBuf> {
    // Nos testes, só com a variável: nenhum teste escreve na lista de verdade.
    let default = || if cfg!(test) { None } else { dub_core::paths::user_cache_dir().map(|d| d.join("projects.json")) };
    std::env::var_os("DUB_PROJECTS_FILE").map(PathBuf::from).or_else(default)
}

fn registry() -> Vec<PathBuf> {
    registry_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_registry(dirs: &[PathBuf]) {
    let Some(path) = registry_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec_pretty(dirs) {
        let _ = std::fs::write(path, json);
    }
}

/// Anota a pasta de um projeto na lista. Falhar aqui não atrapalha a
/// dublagem: o projeto só deixa de aparecer na lista.
pub fn remember(dir: &Path) {
    let Ok(dir) = std::path::absolute(dir) else { return };
    let mut dirs = registry();
    if !dirs.contains(&dir) {
        dirs.push(dir);
        write_registry(&dirs);
    }
}

/// Todos os projetos conhecidos, do maior para o menor: os da lista e os da
/// pasta `dub_work` de onde o comando foi chamado. Pastas que sumiram saem
/// da lista.
pub fn projects() -> Vec<Usage> {
    let mut dirs = registry();
    let known = dirs.len();
    dirs.retain(|d| d.is_dir());
    if dirs.len() != known {
        write_registry(&dirs);
    }
    if let Ok(here) = std::env::current_dir().map(|d| d.join("dub_work")) {
        for entry in std::fs::read_dir(here).into_iter().flatten().flatten() {
            if let Ok(dir) = std::path::absolute(entry.path()) {
                if Project::exists(&dir) && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
    }
    let mut all: Vec<Usage> = dirs.iter().filter_map(|d| measure(d).ok()).filter(|u| u.total() > 0).collect();
    all.sort_by(|a, b| b.total().cmp(&a.total()).then_with(|| a.title.cmp(&b.title)));
    all
}

/// O resultado de uma limpeza.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cleaned {
    pub freed: u64,
    pub left: u64,
}

/// Limpa a pasta de um projeto e diz quanto liberou. Recusa um projeto em
/// uso por outro Dub.
pub fn clean(dir: &Path, keep: Keep, ff: &Ffmpeg) -> Result<Cleaned> {
    let before = measure(dir)?;
    if before.video_only {
        if keep != Keep::None {
            return Ok(Cleaned { freed: 0, left: before.total() });
        }
        std::fs::remove_dir_all(dir).with_context(|| format!("apagar {}", dir.display()))?;
        return Ok(Cleaned { freed: before.total(), left: 0 });
    }
    let lock = ProjectLock::acquire(dir)?;
    let p = Project::load(dir)?;
    match keep {
        Keep::Adjust => {
            let audio = needed_audio(&p);
            let output = p.meta.output.clone();
            let video = p.video();
            for entry in std::fs::read_dir(dir)?.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                let kept = [PROJECT_FILE, CHARACTERS_FILE, SEGMENTS_FILE, LOCK_FILE, AUDIO_CACHE_DIR].contains(&name.as_str())
                    || name.ends_with(".srt")
                    || is_download(&name)
                    || same(&video, &path)
                    || output.as_deref().is_some_and(|o| same(o, &path))
                    || audio.iter().any(|a| same(a, &path) || same(&flac_of(a), &path));
                if !kept {
                    remove(&path)?;
                }
            }
            for wav in audio.iter().filter(|w| w.is_file()) {
                compact(wav, ff)?;
            }
        }
        Keep::Video | Keep::None => {
            let output = p.meta.output.clone().filter(|o| o.is_file());
            drop(lock);
            for entry in std::fs::read_dir(dir)?.flatten() {
                let path = entry.path();
                if keep == Keep::Video && output.as_deref().is_some_and(|o| same(o, &path)) {
                    continue;
                }
                remove(&path)?;
            }
            if keep == Keep::None {
                if let Some(o) = output.filter(|o| !inside(dir, o)) {
                    remove(&o)?;
                }
            }
            // A pasta só fica se o vídeo dublado mora nela.
            let _ = std::fs::remove_dir(dir);
        }
    }
    let left = if dir.is_dir() { measure(dir)?.total() } else { 0 };
    let left = if keep == Keep::Video && !dir.is_dir() { before.result } else { left };
    Ok(Cleaned { freed: before.total().saturating_sub(left), left })
}

fn remove(path: &Path) -> Result<()> {
    let r = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    r.with_context(|| format!("apagar {}", path.display()))
}

/// Troca um WAV pelo FLAC dele, conferindo antes que o som é o mesmo.
fn compact(wav: &Path, ff: &Ffmpeg) -> Result<()> {
    // O ffmpeg escolhe o formato pela extensão: o temporário também termina
    // em `.flac`.
    let part = wav.with_extension("part.flac");
    let checked = ff
        .to_flac(wav, &part)
        .map_err(anyhow::Error::from)
        .and_then(|()| Ok(ff.pcm_md5(wav)? == ff.pcm_md5(&part)?))
        .with_context(|| format!("compactar {}", wav.display()));
    match checked {
        Ok(true) => {
            std::fs::rename(&part, flac_of(wav))?;
            std::fs::remove_file(wav)?;
            Ok(())
        }
        Ok(false) => {
            let _ = std::fs::remove_file(&part);
            bail!("a cópia compactada de {} saiu diferente do original; nada foi apagado", wav.display())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Devolve os WAV de um projeto compactado. Sem nada a fazer, não mexe em
/// nada; quem vai ler os áudios do projeto chama isto antes.
pub fn restore(dir: &Path, ff: &Ffmpeg) -> Result<()> {
    let p = Project::load(dir)?;
    for wav in needed_audio(&p) {
        let flac = flac_of(&wav);
        if wav.is_file() || !flac.is_file() {
            continue;
        }
        let tmp = wav.with_extension("part.wav");
        ff.from_flac(&flac, &tmp).with_context(|| format!("abrir {}", flac.display()))?;
        std::fs::rename(&tmp, &wav)?;
        std::fs::remove_file(&flac)?;
    }
    Ok(())
}

/// [`restore`] para quem só vai ler os áudios: não faz nada, nem procura o
/// ffmpeg, num projeto que não foi compactado.
pub fn ready(dir: &Path) -> Result<()> {
    let p = Project::load(dir)?;
    if needed_audio(&p).iter().any(|w| !w.is_file() && flac_of(w).is_file()) {
        restore(dir, &Ffmpeg::locate()?)?;
    }
    Ok(())
}

/// O que falta para redublar, com o nome de cada arquivo: a redublagem para
/// aqui em vez de entregar um resultado diferente sem avisar.
pub fn missing(p: &Project) -> Vec<PathBuf> {
    let mut files = vec![p.audio(), p.video()];
    files.extend(p.audio_hq());
    if p.meta.separated {
        files.push(p.prepared().voice_path);
        files.extend(p.prepared().background_path);
    }
    files.retain(|f| !f.is_file());
    files
}

/// Tamanho para mostrar a uma pessoa: "122 MB", "1,2 GB".
pub fn human(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectMeta;
    use dub_core::{AudioBuffer, Segment};

    /// Um projeto pequeno de verdade na pasta: os áudios que a redublagem lê,
    /// o que ela recria, um vídeo baixado e o vídeo dublado fora da pasta.
    fn project(root: &Path) -> (PathBuf, PathBuf) {
        let dir = root.join("dub_work").join("teste");
        std::fs::create_dir_all(dir.join(AUDIO_CACHE_DIR)).unwrap();
        std::fs::create_dir_all(dir.join("tts")).unwrap();
        let tone = |hz: f32| AudioBuffer::new(16_000, (0..16_000).map(|i| (i as f32 * hz / 16_000.0).sin() * 0.3).collect());
        for (name, hz) in [("a.wav", 1.0), ("hq.wav", 2.0), ("voice.wav", 3.0), ("bg.wav", 4.0), (VOICE_TRACK, 5.0)] {
            tone(hz).write_wav(dir.join(name)).unwrap();
        }
        for name in ["dub_mix.wav", "vocals_44k.wav", "tts/SEG_0000.wav"] {
            tone(6.0).write_wav(dir.join(name)).unwrap();
        }
        std::fs::write(dir.join(AUDIO_CACHE_DIR).join("abc.wav"), b"fala").unwrap();
        std::fs::write(dir.join("source.mp4"), vec![0u8; 4000]).unwrap();
        let output = root.join("teste.dub.pt-BR.mp4");
        std::fs::write(&output, vec![0u8; 3000]).unwrap();
        let meta: ProjectMeta = serde_json::from_value(serde_json::json!({
            "format": 1, "dub_version": "t", "title": "teste",
            "request": crate::job::JobRequest::default(),
            "video": "source.mp4", "audio": "a.wav", "audio_hq": "hq.wav", "voice_path": "voice.wav",
            "background_path": "bg.wav", "separated": true, "ducked": false, "output": output,
            "transcript_source": "whisper", "unrecognized": []
        }))
        .unwrap();
        let mut line = Segment::new(0, 0.0, 61.0, "one.");
        line.target_text = Some("um.".into());
        Project::from_run(&dir, meta, &[line], |_| Some("pm_alex".into())).save().unwrap();
        (dir, output)
    }

    fn samples(path: &Path) -> Vec<f32> {
        AudioBuffer::read_wav(path).unwrap().samples
    }

    #[test]
    fn a_medida_separa_os_quatro_tipos_de_arquivo() {
        let root = tempfile::tempdir().unwrap();
        let (dir, _) = project(root.path());
        let u = measure(&dir).unwrap();
        assert_eq!((u.title.as_str(), u.seconds), ("teste", 61.0));
        assert_eq!(u.result, 3000);
        assert_eq!(u.download, 4000);
        let wav = size(&dir.join("a.wav"));
        assert!(u.needed > 5 * wav && u.needed < 5 * wav + 4000, "{u:?}");
        assert_eq!(u.rebuildable, 3 * wav);
        assert!(!u.compact && !u.video_only);
    }

    #[test]
    fn manter_o_necessario_devolve_os_mesmos_audios() {
        let Ok(ff) = Ffmpeg::locate() else { return };
        let root = tempfile::tempdir().unwrap();
        let (dir, output) = project(root.path());
        let before: Vec<Vec<f32>> =
            ["a.wav", "hq.wav", "voice.wav", "bg.wav", VOICE_TRACK].iter().map(|n| samples(&dir.join(n))).collect();
        let total = measure(&dir).unwrap().total();

        let done = clean(&dir, Keep::Adjust, &ff).unwrap();
        assert!(done.freed > 0 && done.freed + done.left == total, "{done:?}");
        let u = measure(&dir).unwrap();
        assert!(u.compact && u.rebuildable == 0 && u.download == 4000 && u.result == 3000, "{u:?}");
        assert!(!dir.join("a.wav").exists() && dir.join("a.flac").is_file());
        assert!(!dir.join("dub_mix.wav").exists() && !dir.join("tts").exists());
        assert!(dir.join(AUDIO_CACHE_DIR).join("abc.wav").is_file() && output.is_file());
        // Limpar de novo não tem mais o que tirar.
        assert_eq!(clean(&dir, Keep::Adjust, &ff).unwrap().freed, 0);

        ready(&dir).unwrap();
        let after: Vec<Vec<f32>> =
            ["a.wav", "hq.wav", "voice.wav", "bg.wav", VOICE_TRACK].iter().map(|n| samples(&dir.join(n))).collect();
        assert_eq!(before, after);
        assert!(!dir.join("a.flac").exists());
        assert!(missing(&Project::load(&dir).unwrap()).is_empty());
    }

    #[test]
    fn ficar_so_com_o_video_apaga_a_pasta_e_poupa_o_resultado() {
        let Ok(ff) = Ffmpeg::locate() else { return };
        let root = tempfile::tempdir().unwrap();
        let (dir, output) = project(root.path());
        let done = clean(&dir, Keep::Video, &ff).unwrap();
        assert!(!dir.exists() && output.is_file());
        assert_eq!(done.left, 3000);
    }

    #[test]
    fn apagar_tudo_leva_o_video_dublado_junto() {
        let Ok(ff) = Ffmpeg::locate() else { return };
        let root = tempfile::tempdir().unwrap();
        let (dir, output) = project(root.path());
        let done = clean(&dir, Keep::None, &ff).unwrap();
        assert!(!dir.exists() && !output.exists());
        assert_eq!(done.left, 0);
    }

    #[test]
    fn projeto_em_uso_nao_e_limpo() {
        let Ok(ff) = Ffmpeg::locate() else { return };
        let root = tempfile::tempdir().unwrap();
        let (dir, _) = project(root.path());
        let _busy = ProjectLock::acquire(&dir).unwrap();
        let err = clean(&dir, Keep::Video, &ff).unwrap_err().to_string();
        assert!(err.contains("em uso"), "{err}");
        assert!(dir.join("a.wav").is_file());
    }

    #[test]
    fn a_lista_guarda_os_projetos_e_esquece_os_apagados() {
        let root = tempfile::tempdir().unwrap();
        let (dir, _) = project(root.path());
        let file = root.path().join("projects.json");
        // Só este teste mexe na variável.
        std::env::set_var("DUB_PROJECTS_FILE", &file);
        remember(&dir);
        remember(&dir);
        let listed = projects();
        assert!(listed.iter().any(|u| u.dir == dir && u.title == "teste"), "{listed:?}");
        assert_eq!(registry().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!projects().iter().any(|u| u.dir == dir));
        assert!(registry().is_empty());
        std::env::remove_var("DUB_PROJECTS_FILE");
    }

    #[test]
    fn a_redublagem_sabe_o_que_falta() {
        let root = tempfile::tempdir().unwrap();
        let (dir, _) = project(root.path());
        std::fs::remove_file(dir.join("voice.wav")).unwrap();
        std::fs::remove_file(dir.join("hq.wav")).unwrap();
        let gone = missing(&Project::load(&dir).unwrap());
        assert_eq!(gone, vec![dir.join("hq.wav"), dir.join("voice.wav")]);
    }

    #[test]
    fn os_tamanhos_saem_como_uma_pessoa_le() {
        assert_eq!(human(0), "0 bytes");
        assert_eq!(human(2048), "2 KB");
        assert_eq!(human(122 * 1024 * 1024), "122 MB");
        assert_eq!(human(1288 * 1024 * 1024), "1,3 GB");
    }

    #[test]
    fn as_opcoes_de_limpeza_tem_nome_em_ingles_e_em_portugues() {
        assert_eq!("adjust".parse::<Keep>(), Ok(Keep::Adjust));
        assert_eq!("Vídeo".parse::<Keep>(), Ok(Keep::Video));
        assert_eq!("nada".parse::<Keep>(), Ok(Keep::None));
        assert!("tudo".parse::<Keep>().is_err());
    }

    #[test]
    fn cada_limpeza_libera_mais_que_a_anterior() {
        let u = Usage { result: 13, needed: 54, rebuildable: 45, download: 12, ..Default::default() };
        assert_eq!(u.total(), 124);
        assert_eq!(u.frees(Keep::Adjust), 45 + 27);
        assert_eq!(u.frees(Keep::Video), 111);
        assert_eq!(u.frees(Keep::None), 124);
        // Já compactado: só o que pode ser refeito ainda sai.
        assert_eq!(Usage { compact: true, ..u }.frees(Keep::Adjust), 45);
    }
}
