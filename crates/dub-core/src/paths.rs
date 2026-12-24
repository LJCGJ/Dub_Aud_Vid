//! Onde modelos e dados ficam no disco. Compartilhado por engines nativas e
//! pelo gerenciador de modelos, para que `dub models download` grave exatamente
//! onde as engines procuram.
//!
//! Ordem de busca (a primeira existente ganha para leitura; para escrita, a
//! primeira gravável):
//! 1. `DUB_MODELS_DIR`
//! 2. `<pasta do executável>/models` — layout portátil (zip do release)
//! 3. `~/.cache/dub` (Linux/macOS) ou `%LOCALAPPDATA%\dub` (Windows)

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelKind {
    Whisper,
    Voice,
    Translate,
    /// Separação voz/instrumental (MDX-Net).
    Separate,
    /// Modelo + vozes do Kokoro.
    Kokoro,
    /// Impressão de voz para identificar falantes (WeSpeaker).
    Speaker,
    /// Leitor da legenda que o vídeo mostra na tela (PP-OCR).
    ScreenText,
}

impl ModelKind {
    pub fn subdir(self) -> &'static str {
        match self {
            ModelKind::Whisper => "whisper",
            ModelKind::Voice => "voices",
            ModelKind::Translate => "translate",
            ModelKind::Separate => "separate",
            ModelKind::Kokoro => "kokoro",
            ModelKind::Speaker => "speaker",
            ModelKind::ScreenText => "screen-text",
        }
    }
    pub fn all() -> [ModelKind; 7] {
        [
            ModelKind::Whisper,
            ModelKind::Voice,
            ModelKind::Translate,
            ModelKind::Separate,
            ModelKind::Kokoro,
            ModelKind::Speaker,
            ModelKind::ScreenText,
        ]
    }
}

impl std::fmt::Display for ModelKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.subdir())
    }
}

/// Raízes candidatas, em ordem de prioridade.
pub fn model_roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("DUB_MODELS_DIR") {
        v.push(PathBuf::from(d));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join("models"));
        }
    }
    if let Some(cache) = user_cache_dir() {
        v.push(cache);
    }
    v
}

/// Pastas onde procurar modelos de um tipo (todas as raízes + subpasta).
pub fn model_dirs(kind: ModelKind) -> Vec<PathBuf> {
    model_roots().into_iter().map(|r| r.join(kind.subdir())).collect()
}

/// Pasta onde **gravar** novos modelos: a primeira raiz que já existe e é
/// gravável; senão, o cache do usuário.
pub fn install_dir(kind: ModelKind) -> PathBuf {
    for root in model_roots() {
        if root.is_dir() && is_writable(&root) {
            return root.join(kind.subdir());
        }
    }
    user_cache_dir().unwrap_or_else(|| PathBuf::from("models")).join(kind.subdir())
}

/// A pasta do Dub no perfil do usuário: os modelos, quando não há outra
/// pasta escolhida, e a lista de projetos.
pub fn user_cache_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("dub"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .map(|c| c.join("dub"))
    }
}

fn is_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".dub-write-test");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

/// Procura um arquivo (ou pasta) pelo nome em todas as pastas do tipo.
pub fn find(kind: ModelKind, name: &str) -> Option<PathBuf> {
    model_dirs(kind).into_iter().map(|d| d.join(name)).find(|p| p.exists())
}

/// Hash FNV-1a de 64 bits em hexadecimal. Estável entre versões e plataformas
/// (ao contrário do `DefaultHasher`), como um nome de arquivo de cache exige.
pub fn stable_hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Impressão digital barata de um arquivo de modelo: tamanho mais o hash do
/// começo e do fim (64 KiB cada). Um modelo trocado por outra versão muda de
/// impressão; copiar ou mover o mesmo arquivo, não.
pub fn file_fingerprint(path: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: u64 = 64 * 1024;
    let Ok(mut f) = std::fs::File::open(path) else { return "ausente".into() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = Vec::new();
    let _ = (&mut f).take(CHUNK).read_to_end(&mut buf);
    if len > CHUNK {
        let _ = f.seek(SeekFrom::Start(len - CHUNK.min(len)));
        let _ = (&mut f).take(CHUNK).read_to_end(&mut buf);
    }
    format!("{len:x}-{}", stable_hash(&buf))
}
