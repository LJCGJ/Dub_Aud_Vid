//! Projeto de dublagem: o que fica guardado de um vídeo para revisar e
//! redublar sem refazer tudo.
//!
//! Três coisas separadas, cada uma com o seu identificador:
//!
//! - **personagem** (`character_id`): a identidade editável — nome e voz;
//! - **voz** (`voice_id`): um pacote do catálogo de vozes instaladas, que o
//!   projeto só referencia;
//! - **fala** (`segment_id`): um trecho do vídeo, ligado a um personagem.
//!
//! O agrupamento acústico da identificação de falantes (`speaker`, nas falas,
//! e `speaker_id`, no personagem) é só a origem do personagem: trocar a voz,
//! o nome ou a fala de dono não mexe nele.
//!
//! Na pasta do projeto:
//!
//! ```text
//! project.json      vídeo, trilhas separadas e opções da dublagem
//! characters.json   personagens e a voz de cada um
//! segments.json     falas: tempo, texto, tradução, personagem, assinatura
//! audio_cache/      áudio de cada fala, pelo nome da assinatura
//! ```
//!
//! A redublagem seletiva sai da assinatura: ela junta texto, voz, modelo e
//! parâmetros, e o áudio de uma fala só é gerado se não houver no cache um
//! arquivo com a assinatura dela. Renomear um personagem não muda assinatura
//! nenhuma; trocar a voz dele muda a das falas dele e só delas.

use crate::job::JobRequest;
use anyhow::{anyhow, bail, Context, Result};
use dub_core::{Gender, Prepared, Segment, Speaker, SpeakerStatus};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PROJECT_FILE: &str = "project.json";
pub const CHARACTERS_FILE: &str = "characters.json";
pub const SEGMENTS_FILE: &str = "segments.json";
pub const LOCK_FILE: &str = "project.lock";
pub const AUDIO_CACHE_DIR: &str = "audio_cache";
/// Versão do formato dos arquivos do projeto.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub format: u32,
    /// Versão do Dub que criou o projeto.
    pub dub_version: String,
    pub title: String,
    /// Opções da dublagem original (idiomas, ganhos, modo de conteúdo…).
    pub request: JobRequest,
    /// Vídeo de origem (o arquivo local, já baixado se veio de uma URL).
    pub video: PathBuf,
    /// Áudio original em 16 kHz mono e, se houver, em alta qualidade.
    pub audio: PathBuf,
    pub audio_hq: Option<PathBuf>,
    /// Voz isolada e fundo (ver [`Prepared`]).
    pub voice_path: PathBuf,
    pub background_path: Option<PathBuf>,
    pub separated: bool,
    pub ducked: bool,
    /// Último vídeo dublado gerado.
    pub output: Option<PathBuf>,
    #[serde(default)]
    pub transcript_source: String,
    /// Trechos (início, fim) com voz e quase nenhum texto reconhecido na
    /// transcrição: fala possivelmente perdida, para conferir.
    #[serde(default)]
    pub unrecognized: Vec<(f64, f64)>,
    /// O projeto mudou de um jeito que nenhuma fala registra (uma fala foi
    /// tirada): o vídeo exportado está desatualizado até a próxima redublagem.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_changes: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    pub character_id: String,
    /// Nome editável; não entra na assinatura do áudio.
    pub name: String,
    /// Grupo acústico de onde o personagem veio (`None`: criado à mão).
    pub speaker_id: Option<String>,
    /// Voz do catálogo instalado. `None`: a dublagem escolhe.
    pub voice_id: Option<String>,
    pub gender: Option<Gender>,
    /// Tom mediano da voz original, em Hz.
    pub f0_hz: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<dub_core::pipeline::VoiceTuning>,
    /// O usuário respondeu se a voz é de homem ou de mulher: a pergunta não
    /// volta.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gender_reviewed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    pub segment_id: String,
    pub character_id: Option<String>,
    /// O usuário conferiu o personagem desta fala: sai da lista de revisão.
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default)]
    pub pending_audio: bool,
    /// Onde a fala dublada termina na trilha da última (re)dublagem, depois do
    /// encaixe no tempo. Ausente em projetos antigos e em falas não dubladas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dub_end: Option<f64>,
    /// O usuário respondeu que esta fala repetida é do ator mesmo.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_ok: bool,
    #[serde(flatten)]
    pub segment: Segment,
}

/// Trava do projeto entre processos: a CLI e o app não gravam na mesma pasta
/// ao mesmo tempo. Vale enquanto o valor existir; o sistema a solta sozinho se
/// o programa cair.
#[derive(Debug)]
pub struct ProjectLock(#[allow(dead_code)] std::fs::File);

impl ProjectLock {
    pub fn acquire(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(LOCK_FILE);
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(std::fs::TryLockError::WouldBlock) => {
                bail!("Este projeto está em uso por outro Dub (CLI ou app). Espere terminar e tente de novo.")
            }
            Err(std::fs::TryLockError::Error(e)) => Err(e).with_context(|| format!("travar {}", path.display())),
        }
    }
}

impl Line {
    /// Fala cujo personagem a identificação automática não confirmou e que
    /// ninguém conferiu ainda.
    pub fn needs_review(&self) -> bool {
        !self.reviewed && matches!(self.segment.speaker_status, Some(s) if s != SpeakerStatus::Confirmed)
    }
}

#[derive(Debug, Clone)]
pub struct Project {
    pub dir: PathBuf,
    pub meta: ProjectMeta,
    pub characters: Vec<Character>,
    pub lines: Vec<Line>,
}

/// Resumo de um personagem para a CLI e o app.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterSummary {
    #[serde(flatten)]
    pub character: Character,
    pub lines: usize,
    pub seconds: f64,
    pub needs_review: usize,
    /// "confirmed" quando nenhuma fala dele espera revisão.
    pub assignment_status: String,
}

fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = std::fs::read_to_string(path).with_context(|| format!("ler {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("interpretar {}", path.display()))
}

/// Prepara o arquivo inteiro antes de substituir o JSON do projeto.
fn write_tmp<T: Serialize>(path: &Path, value: &T) -> Result<PathBuf> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(value)?).with_context(|| format!("gravar {}", tmp.display()))?;
    Ok(tmp)
}

impl Project {
    pub fn exists(dir: &Path) -> bool {
        dir.join(PROJECT_FILE).is_file() && dir.join(CHARACTERS_FILE).is_file() && dir.join(SEGMENTS_FILE).is_file()
    }

    pub fn load(dir: &Path) -> Result<Self> {
        if !Self::exists(dir) {
            bail!(
                "{} não é um projeto do Dub (faltam {PROJECT_FILE}, {CHARACTERS_FILE} ou {SEGMENTS_FILE}); \
                 o projeto é criado ao dublar um vídeo, na pasta de trabalho",
                dir.display()
            );
        }
        let mut meta: ProjectMeta = read(&dir.join(PROJECT_FILE))?;
        if meta.format > FORMAT_VERSION {
            bail!("projeto criado por uma versão mais nova do Dub (formato {}); atualize o Dub", meta.format);
        }
        if let Some(output) = &mut meta.output {
            if output.is_relative() {
                *output = std::path::absolute(dir)?.join(&*output);
            }
        }
        let project = Self {
            dir: dir.to_path_buf(),
            meta,
            characters: read(&dir.join(CHARACTERS_FILE))?,
            lines: read(&dir.join(SEGMENTS_FILE))?,
        };
        project.validate()?;
        Ok(project)
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        std::fs::create_dir_all(&self.dir)?;
        let mut meta = self.meta.clone();
        meta.output = meta.output.as_deref().map(|p| portable(&self.dir, &self.resolve(p)));
        let files = [
            (PROJECT_FILE, write_tmp(&self.dir.join(PROJECT_FILE), &meta)?),
            (CHARACTERS_FILE, write_tmp(&self.dir.join(CHARACTERS_FILE), &self.characters)?),
            (SEGMENTS_FILE, write_tmp(&self.dir.join(SEGMENTS_FILE), &self.lines)?),
        ];
        // Só substitui os arquivos definitivos depois de preparar os três.
        for (name, tmp) in files {
            let path = self.dir.join(name);
            std::fs::rename(&tmp, &path).with_context(|| format!("gravar {}", path.display()))?;
        }
        Ok(())
    }

    /// Os arquivos podem ser editados à mão: confere o que a redublagem assume.
    fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for c in &self.characters {
            if c.tuning.is_some_and(|t| !t.valid()) {
                bail!("ajuste vocal inválido em {}", c.character_id);
            }
            if !seen.insert(c.character_id.as_str()) {
                bail!("personagem repetido em {CHARACTERS_FILE}: {}", c.character_id);
            }
        }
        let mut segment_ids = std::collections::HashSet::new();
        let mut indices = std::collections::HashSet::new();
        for l in &self.lines {
            if !segment_ids.insert(l.segment_id.as_str()) {
                bail!("fala {} repetida em {SEGMENTS_FILE} (segment_id)", l.segment_id);
            }
            if !indices.insert(l.segment.index) {
                bail!("a fala {} tem índice repetido ({})", l.segment_id, l.segment.index);
            }
            if let Some(c) = &l.character_id {
                if !seen.contains(c.as_str()) {
                    bail!("a fala {} aponta para o personagem {c}, que não existe em {CHARACTERS_FILE}", l.segment_id);
                }
            }
            if l.segment.start < 0.0 || l.segment.end < 0.0 {
                bail!("a fala {} tem tempo negativo", l.segment_id);
            }
            if l.segment.end <= l.segment.start {
                bail!("a fala {} termina antes de começar ou no mesmo instante", l.segment_id);
            }
            if !l.segment.is_singing() && l.segment.target_text.as_deref().is_none_or(|t| t.trim().is_empty()) {
                bail!("a fala {} está sem tradução (target_text); a redublagem não traduz", l.segment_id);
            }
        }
        Ok(())
    }

    /// Monta o projeto a partir de uma dublagem recém-feita. `voice_of` diz
    /// qual voz a dublagem usou para uma fala.
    pub fn from_run(dir: &Path, meta: ProjectMeta, segments: &[Segment], voice_of: impl Fn(&Segment) -> Option<String>) -> Self {
        let mut characters: Vec<Character> = Vec::new();
        let mut lines = Vec::with_capacity(segments.len());
        for s in segments {
            let speaker_id = s.speaker.as_ref().map(|x| x.0.clone());
            // Canto não é dublado: não pertence ao elenco.
            let character_id = if s.is_singing() {
                None
            } else {
                let found = characters.iter().position(|c| c.speaker_id == speaker_id);
                let i = found.unwrap_or_else(|| {
                    let n = characters.len() + 1;
                    characters.push(Character {
                        character_id: format!("CHAR_{n:03}"),
                        name: format!("Personagem {n}"),
                        speaker_id: speaker_id.clone(),
                        voice_id: voice_of(s),
                        gender: s.gender,
                        f0_hz: s.f0_hz,
                        tuning: None,
                        gender_reviewed: false,
                    });
                    n - 1
                });
                Some(characters[i].character_id.clone())
            };
            lines.push(Line {
                segment_id: format!("SEG_{:04}", s.index + 1),
                character_id,
                reviewed: false,
                pending_audio: false,
                dub_end: None,
                repeat_ok: false,
                segment: s.clone(),
            });
        }
        Self { dir: dir.to_path_buf(), meta, characters, lines }
    }

    #[cfg(test)]
    pub(crate) fn clone_for_test(&self) -> Self {
        Self { dir: self.dir.clone(), meta: self.meta.clone(), characters: self.characters.clone(), lines: self.lines.clone() }
    }

    /// Acha um personagem pelo id, pelo nome ou pelo número (1 = o primeiro).
    pub fn find_character(&self, key: &str) -> Result<usize> {
        let k = key.trim();
        if let Some(i) = self.characters.iter().position(|c| c.character_id.eq_ignore_ascii_case(k)) {
            return Ok(i);
        }
        let by_name: Vec<usize> =
            (0..self.characters.len()).filter(|i| self.characters[*i].name.to_lowercase() == k.to_lowercase()).collect();
        match by_name.as_slice() {
            [i] => return Ok(*i),
            [] => {}
            _ => bail!("há mais de um personagem chamado '{k}'; use o id (CHAR_…)"),
        }
        if let Ok(n) = k.parse::<usize>() {
            if (1..=self.characters.len()).contains(&n) {
                return Ok(n - 1);
            }
        }
        let known: Vec<String> = self.characters.iter().map(|c| format!("{} ({})", c.character_id, c.name)).collect();
        Err(anyhow!("personagem '{k}' não encontrado; existem: {}", known.join(", ")))
    }

    /// Acha uma fala pelo id (`SEG_0007`) ou pelo número, o mesmo da legenda.
    pub fn find_line(&self, key: &str) -> Result<usize> {
        let k = key.trim();
        if let Some(i) = self.lines.iter().position(|l| l.segment_id.eq_ignore_ascii_case(k)) {
            return Ok(i);
        }
        if let Ok(n) = k.parse::<usize>() {
            if let Some(i) = self.lines.iter().position(|l| l.segment.index + 1 == n) {
                return Ok(i);
            }
        }
        Err(anyhow!("fala '{k}' não encontrada; o projeto tem {} falas (1 a {})", self.lines.len(), self.lines.len()))
    }

    pub fn rename(&mut self, character: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("o nome não pode ficar vazio");
        }
        let i = self.find_character(character)?;
        self.characters[i].name = name.to_string();
        Ok(())
    }

    /// Troca a voz de um personagem. `known` é o catálogo instalado; vazio
    /// quando não dá para consultar (a redublagem confere de novo).
    pub fn set_voice(&mut self, character: &str, voice: &str, known: &[String]) -> Result<()> {
        if !known.is_empty() && !known.iter().any(|v| v == voice) {
            bail!("voz '{voice}' não está instalada; disponíveis: {}", known.join(", "));
        }
        let i = self.find_character(character)?;
        if self.characters[i].voice_id.as_deref() != Some(voice) {
            self.characters[i].tuning = None;
            for line in &mut self.lines {
                if line.character_id.as_ref() == Some(&self.characters[i].character_id) {
                    line.pending_audio = true;
                }
            }
        }
        self.characters[i].voice_id = Some(voice.to_string());
        Ok(())
    }

    /// Corrige o personagem de uma fala; ela sai da lista de revisão.
    pub fn assign(&mut self, line: &str, character: &str) -> Result<()> {
        let c = self.find_character(character)?;
        let l = self.find_line(line)?;
        if self.lines[l].segment.is_singing() {
            bail!("a fala {} é canto (voz original mantida) e não tem personagem", self.lines[l].segment_id);
        }
        if self.lines[l].character_id.as_ref() != Some(&self.characters[c].character_id) {
            self.lines[l].pending_audio = true;
            // O ajuste de voz olha o gênero da fala: ela passa a ter o do
            // personagem que a recebeu, não o de quem a identificação achou.
            if let Some(g) = self.characters[c].gender {
                self.lines[l].segment.gender = Some(g);
            }
        }
        self.lines[l].character_id = Some(self.characters[c].character_id.clone());
        self.lines[l].reviewed = true;
        Ok(())
    }

    /// Marca como conferida uma fala que a identificação deixou em dúvida.
    pub fn confirm(&mut self, line: &str) -> Result<()> {
        let l = self.find_line(line)?;
        self.lines[l].reviewed = true;
        Ok(())
    }

    /// Troca a tradução de uma fala.
    pub fn set_text(&mut self, line: &str, text: &str) -> Result<()> {
        let text = text.trim();
        if text.is_empty() {
            bail!("a tradução não pode ficar vazia");
        }
        let l = self.find_line(line)?;
        if self.lines[l].segment.target_text.as_deref() != Some(text) {
            self.lines[l].pending_audio = true;
        }
        self.lines[l].segment.target_text = Some(text.to_string());
        Ok(())
    }

    /// Cria um personagem à mão (para separar uma voz que a identificação juntou a outra).
    pub fn add_character(&mut self, name: &str, voice: Option<&str>, known: &[String]) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            bail!("o nome não pode ficar vazio");
        }
        if let Some(v) = voice {
            if !known.is_empty() && !known.iter().any(|k| k == v) {
                bail!("voz '{v}' não está instalada; disponíveis: {}", known.join(", "));
            }
        }
        let n = (1..).find(|n| !self.characters.iter().any(|c| c.character_id == format!("CHAR_{n:03}"))).unwrap_or(1);
        let id = format!("CHAR_{n:03}");
        self.characters.push(Character {
            character_id: id.clone(),
            name: name.to_string(),
            speaker_id: None,
            voice_id: voice.map(str::to_string),
            gender: None,
            f0_hz: None,
            tuning: None,
            gender_reviewed: false,
        });
        Ok(id)
    }

    pub fn summaries(&self) -> Vec<CharacterSummary> {
        self.characters
            .iter()
            .map(|c| {
                let mine: Vec<&Line> = self.lines.iter().filter(|l| l.character_id.as_deref() == Some(&c.character_id)).collect();
                let needs_review = mine.iter().filter(|l| l.needs_review()).count();
                CharacterSummary {
                    character: c.clone(),
                    lines: mine.len(),
                    seconds: mine.iter().map(|l| l.segment.duration()).sum(),
                    needs_review,
                    assignment_status: if needs_review == 0 { "confirmed".into() } else { "uncertain".into() },
                }
            })
            .collect()
    }

    /// Voz fixada de cada personagem, para a engine de síntese.
    pub fn pins(&self) -> Vec<(String, String)> {
        self.characters.iter().filter_map(|c| c.voice_id.clone().map(|v| (c.character_id.clone(), v))).collect()
    }

    fn resolve(&self, p: &Path) -> PathBuf {
        if p.is_relative() {
            self.dir.join(p)
        } else {
            p.to_path_buf()
        }
    }

    pub fn audio(&self) -> PathBuf {
        self.resolve(&self.meta.audio)
    }

    pub fn audio_hq(&self) -> Option<PathBuf> {
        self.meta.audio_hq.as_deref().map(|p| self.resolve(p))
    }

    pub fn video(&self) -> PathBuf {
        self.resolve(&self.meta.video)
    }

    pub fn audio_cache(&self) -> PathBuf {
        self.dir.join(AUDIO_CACHE_DIR)
    }

    /// As falas prontas para o pipeline. O falante de cada fala passa a ser o
    /// **personagem**: é por ele que a engine escolhe a voz e que o ajuste de
    /// tom e timbre é calculado.
    pub fn prepared(&self) -> Prepared {
        let segments = self
            .lines
            .iter()
            .map(|l| {
                let mut s = l.segment.clone();
                s.speaker = l.character_id.clone().map(Speaker);
                s.tuning =
                    self.characters.iter().find(|c| Some(&c.character_id) == l.character_id.as_ref()).and_then(|c| c.tuning);
                s.dubbed_wav = None;
                s
            })
            .collect();
        Prepared {
            segments,
            voice_path: self.resolve(&self.meta.voice_path),
            background_path: self.meta.background_path.as_deref().map(|p| self.resolve(p)),
            separated: self.meta.separated,
            ducked: self.meta.ducked,
            unrecognized: self.meta.unrecognized.clone(),
        }
    }

    /// Há edição que o vídeo exportado ainda não tem.
    pub fn has_pending(&self) -> bool {
        self.meta.pending_changes || self.lines.iter().any(|l| l.pending_audio)
    }

    /// Guarda a assinatura de áudio de cada fala depois de uma redublagem.
    pub fn record_audio(&mut self, synthesized: &[Segment]) {
        for s in synthesized {
            if let Some(l) = self.lines.iter_mut().find(|l| l.segment.index == s.index) {
                l.segment.audio_hash = s.audio_hash.clone();
                l.pending_audio = false;
            }
        }
    }

    /// Registra onde cada fala dublada terminou na trilha desta dublagem.
    pub fn record_placement(&mut self, dub_ends: &[(usize, f64)]) {
        for l in &mut self.lines {
            l.dub_end = dub_ends.iter().find(|(i, _)| *i == l.segment.index).map(|(_, end)| *end);
        }
    }
}

/// Guarda um caminho relativo à pasta do projeto quando ele está dentro dela:
/// o projeto continua valendo se a pasta for movida (para outro disco, por exemplo).
pub fn portable(dir: &Path, path: &Path) -> PathBuf {
    // A saída pode ainda não existir. Resolve a parte do caminho que já
    // existe para usar a mesma base da pasta do projeto, inclusive no Windows.
    let abs = |p: &Path| {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        for ancestor in p.ancestors() {
            if let Ok(resolved) = std::fs::canonicalize(ancestor) {
                return if ancestor == p { resolved } else { resolved.join(p.strip_prefix(ancestor).unwrap()) };
            }
        }
        p
    };
    let path = abs(path);
    match path.strip_prefix(abs(dir)) {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> ProjectMeta {
        ProjectMeta {
            format: FORMAT_VERSION,
            dub_version: "teste".into(),
            title: "t".into(),
            request: JobRequest::default(),
            video: "v.mp4".into(),
            audio: "a.wav".into(),
            audio_hq: None,
            voice_path: "voz.wav".into(),
            background_path: None,
            separated: false,
            ducked: true,
            output: None,
            transcript_source: "áudio".into(),
            unrecognized: Vec::new(),
            pending_changes: false,
        }
    }

    fn sample(dir: &Path) -> Project {
        let line = |i: usize, who: &str, status: SpeakerStatus| {
            let mut s = Segment::new(i, i as f64 * 3.0, i as f64 * 3.0 + 2.0, "source");
            s.speaker = Some(Speaker(who.into()));
            s.speaker_status = Some(status);
            s.target_text = Some(format!("fala {i}"));
            s.audio_hash = Some(format!("hash{i}"));
            s
        };
        let segs = vec![
            line(0, "falante-1", SpeakerStatus::Confirmed),
            line(1, "falante-2", SpeakerStatus::Confirmed),
            line(2, "falante-1", SpeakerStatus::Uncertain),
        ];
        Project::from_run(dir, meta(), &segs, |s| {
            Some(if s.speaker.as_ref().unwrap().0 == "falante-1" { "voz_a" } else { "voz_b" }.to_string())
        })
    }

    #[test]
    fn previa_mede_cache_e_bloqueia_edicao_pendente() {
        if dub_media::Ffmpeg::locate().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        let tone = |hz: f32| {
            let samples = (0..32_000).map(|i| 0.3 * (std::f32::consts::TAU * hz * i as f32 / 16_000.0).sin()).collect();
            dub_core::AudioBuffer::new(16_000, samples)
        };
        std::fs::create_dir_all(p.audio_cache()).unwrap();
        tone(120.0).write_wav(dir.path().join("voz.wav")).unwrap();
        tone(200.0).write_wav(p.audio_cache().join("0123456789abcdef.wav")).unwrap();
        p.lines[0].segment.audio_hash = Some("0123456789abcdef".into());
        p.save().unwrap();
        let preview = crate::tuning::preview(dir.path(), "1", false).unwrap();
        assert_eq!(preview.used, 1);
        let t = preview.change.profile.unwrap();
        assert!(t.valid() && t.semitones < -3.9);
        p.set_text("1", "Outro texto").unwrap();
        p.save().unwrap();
        assert!(crate::tuning::preview(dir.path(), "1", false).is_err());
    }

    #[test]
    fn perfil_do_personagem_persiste_e_nao_altera_o_cache() {
        use dub_core::pipeline::VoiceTuning;
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        let t = VoiceTuning { semitones: -1.5, tilt: 0.08, bass_db: 1.0, speed: 1.02 };
        p.characters[0].tuning = Some(t);
        p.meta.output = Some(dir.path().join("saida.mp4"));
        p.save().unwrap();
        let mut q = Project::load(dir.path()).unwrap();
        let prepared = q.prepared();
        assert_eq!(prepared.segments[0].tuning, Some(t));
        assert_eq!(prepared.segments[1].tuning, None);
        assert_eq!(prepared.segments[2].tuning, Some(t));
        assert_eq!(prepared.segments[0].audio_hash.as_deref(), Some("hash0"));
        let reset = crate::tuning::preview(dir.path(), "1", true).unwrap().change;
        let mut changed = q.clone();
        changed.rename("1", "Novo").unwrap();
        assert!(crate::tuning::apply(&mut changed, &reset).is_err());
        let output = crate::tuning::apply(&mut q, &reset).unwrap();
        assert_ne!(Some(output), q.meta.output);
        assert_eq!(q.characters[0].tuning, None);
        let mut saved = Project::load(dir.path()).unwrap();
        assert_eq!(saved.characters[0].tuning, Some(t));
        saved.set_voice("1", "outra", &[]).unwrap();
        assert_eq!(saved.characters[0].tuning, None);
        assert!(saved.lines[0].pending_audio && !saved.lines[1].pending_audio);
    }

    #[test]
    fn characters_come_from_speakers_and_survive_save_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        assert_eq!(p.characters.len(), 2);
        assert_eq!(p.characters[0].character_id, "CHAR_001");
        assert_eq!(p.characters[0].speaker_id.as_deref(), Some("falante-1"));
        assert_eq!(p.characters[1].voice_id.as_deref(), Some("voz_b"));
        p.rename("CHAR_001", "Marcus").unwrap();
        p.set_voice("Marcus", "voz_c", &["voz_a".into(), "voz_c".into()]).unwrap();
        p.save().unwrap();
        let q = Project::load(dir.path()).unwrap();
        assert_eq!(q.characters, p.characters);
        assert_eq!(q.lines.len(), 3);
        assert_eq!(q.lines[2].segment.target_text.as_deref(), Some("fala 2"));
        assert_eq!(q.lines[2].segment.audio_hash.as_deref(), Some("hash2"));
        // O agrupamento acústico continua guardado: a identidade não se perde.
        assert_eq!(q.characters[0].speaker_id.as_deref(), Some("falante-1"));
        assert_eq!(q.lines[0].segment.speaker.as_ref().unwrap().0, "falante-1");
    }

    #[test]
    fn edits_touch_only_what_they_say() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        let before = p.prepared();
        // Renomear não muda nada do que a dublagem vê.
        p.rename("1", "Marcus").unwrap();
        let after = p.prepared();
        for (a, b) in before.segments.iter().zip(&after.segments) {
            assert_eq!((a.speaker.clone(), a.target_text.clone()), (b.speaker.clone(), b.target_text.clone()));
        }
        // A dublagem recebe o personagem como falante.
        assert_eq!(after.segments[0].speaker.as_ref().unwrap().0, "CHAR_001");
        // Corrigir uma fala muda só ela.
        p.assign("3", "CHAR_002").unwrap();
        let fixed = p.prepared();
        assert_eq!(fixed.segments[2].speaker.as_ref().unwrap().0, "CHAR_002");
        assert_eq!(fixed.segments[0].speaker.as_ref().unwrap().0, "CHAR_001");
        assert_eq!(fixed.segments[1].speaker.as_ref().unwrap().0, "CHAR_002");
        // Voz desconhecida é recusada antes de gastar tempo redublando.
        assert!(p.set_voice("Marcus", "nao_existe", &["voz_a".into()]).is_err());
        assert!(p.assign("99", "Marcus").is_err());
        assert!(p.assign("1", "ninguém").is_err());
    }

    #[test]
    fn uncertain_lines_stay_listed_until_someone_reviews_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        let review = |p: &Project| p.lines.iter().filter(|l| l.needs_review()).map(|l| l.segment_id.clone()).collect::<Vec<_>>();
        assert_eq!(review(&p), vec!["SEG_0003"]);
        assert_eq!(p.summaries()[0].assignment_status, "uncertain");
        // Salvar, reabrir, trocar voz e texto: a fala continua esperando revisão.
        p.set_text("SEG_0003", "nova tradução").unwrap();
        p.set_voice("CHAR_001", "voz_b", &[]).unwrap();
        p.save().unwrap();
        let mut q = Project::load(dir.path()).unwrap();
        assert_eq!(review(&q), vec!["SEG_0003"]);
        // Só a conferência (ou a correção) tira da lista.
        q.confirm("3").unwrap();
        assert!(review(&q).is_empty());
        assert_eq!(q.summaries()[0].assignment_status, "confirmed");
    }

    #[test]
    fn a_new_character_can_be_added_by_hand() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        let id = p.add_character("Claptrap", Some("voz_b"), &["voz_b".into()]).unwrap();
        assert_eq!(id, "CHAR_003");
        p.assign("2", "Claptrap").unwrap();
        assert_eq!(p.pins().len(), 3);
        p.save().unwrap();
        assert_eq!(Project::load(dir.path()).unwrap().lines[1].character_id.as_deref(), Some("CHAR_003"));
    }

    #[test]
    fn hand_edited_files_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        p.save().unwrap();
        p.lines[0].character_id = Some("CHAR_999".into());
        assert!(p.save().is_err());
        assert!(Project::load(&dir.path().join("nada")).is_err());
    }

    #[test]
    fn invalid_lines_are_rejected_on_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let check = |edit: fn(&mut Project), id: &str, reason: &str| {
            let mut p = sample(dir.path());
            p.save().unwrap();
            edit(&mut p);
            let err = p.save().unwrap_err().to_string();
            assert!(err.contains(id) && err.contains(reason), "{err}");
            std::fs::write(dir.path().join(SEGMENTS_FILE), serde_json::to_vec(&p.lines).unwrap()).unwrap();
            let err = Project::load(dir.path()).unwrap_err().to_string();
            assert!(err.contains(id) && err.contains(reason), "{err}");
        };
        check(|p| p.lines[1].segment_id = p.lines[0].segment_id.clone(), "SEG_0001", "segment_id");
        check(|p| p.lines[1].segment.index = p.lines[0].segment.index, "SEG_0002", "índice repetido");
        check(|p| p.lines[1].segment.start = -1.0, "SEG_0002", "tempo negativo");
        check(|p| p.lines[1].segment.end = -1.0, "SEG_0002", "tempo negativo");
        check(|p| p.lines[1].segment.end = 1.0, "SEG_0002", "termina antes");
        check(|p| p.lines[1].segment.end = p.lines[1].segment.start, "SEG_0002", "mesmo instante");
        check(|p| p.lines[1].segment.target_text = None, "SEG_0002", "target_text");
        check(|p| p.lines[1].segment.target_text = Some(" ".into()), "SEG_0002", "target_text");

        let mut p = sample(dir.path());
        p.lines[1].segment.kind = dub_core::SegmentKind::Singing;
        p.lines[1].segment.target_text = None;
        p.lines[1].character_id = None;
        p.save().unwrap();
        assert!(Project::load(dir.path()).is_ok());
    }

    #[test]
    fn failed_preparation_keeps_all_previous_json_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = sample(dir.path());
        p.save().unwrap();
        let files = [PROJECT_FILE, CHARACTERS_FILE, SEGMENTS_FILE];
        let before = files.map(|name| std::fs::read(dir.path().join(name)).unwrap());
        p.meta.title = "novo título".into();
        p.rename("1", "Marcus").unwrap();
        p.set_text("1", "nova tradução").unwrap();

        let blocked = dir.path().join(SEGMENTS_FILE).with_extension("json.tmp");
        std::fs::create_dir(&blocked).unwrap();
        assert!(p.save().is_err());
        assert_eq!(files.map(|name| std::fs::read(dir.path().join(name)).unwrap()), before);
        // O carregamento lê os JSON definitivos, mesmo com temporários órfãos.
        assert_eq!(Project::load(dir.path()).unwrap().meta.title, "t");
        std::fs::remove_dir(blocked).unwrap();
        p.save().unwrap();
        let reopened = Project::load(dir.path()).unwrap();
        assert_eq!(reopened.meta.title, "novo título");
        assert_eq!(reopened.characters[0].name, "Marcus");
        assert_eq!(reopened.lines[0].segment.target_text.as_deref(), Some("nova tradução"));
        assert!(files.iter().all(|name| !dir.path().join(name).with_extension("json.tmp").exists()));
    }

    #[test]
    fn output_inside_project_follows_the_moved_directory() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("projeto");
        std::fs::create_dir(&dir).unwrap();
        let relative = PathBuf::from("saida").join("video.mp4");
        let mut p = sample(&dir);
        // O projeto é salvo antes de o vídeo de saída ser criado.
        p.meta.output = Some(dir.join(&relative));
        p.save().unwrap();
        let stored: ProjectMeta = read(&dir.join(PROJECT_FILE)).unwrap();
        assert_eq!(stored.output.as_ref(), Some(&relative));

        let moved = root.path().join("movido");
        std::fs::rename(&dir, &moved).unwrap();
        let mut p = Project::load(&moved).unwrap();
        assert_eq!(p.meta.output, Some(moved.join(&relative)));
        p.save().unwrap();
        let stored: ProjectMeta = read(&moved.join(PROJECT_FILE)).unwrap();
        assert_eq!(stored.output, Some(relative));

        let external = root.path().join("externo.mp4");
        p.meta.output = Some(external.clone());
        p.save().unwrap();
        let stored: ProjectMeta = read(&moved.join(PROJECT_FILE)).unwrap();
        assert_eq!(stored.output, Some(std::fs::canonicalize(root.path()).unwrap().join("externo.mp4")));
        assert_eq!(Project::load(&moved).unwrap().meta.output, stored.output);
    }

    #[test]
    fn dois_processos_nao_travam_o_mesmo_projeto() {
        let dir = tempfile::tempdir().unwrap();
        let first = ProjectLock::acquire(dir.path()).unwrap();
        let err = ProjectLock::acquire(dir.path()).unwrap_err().to_string();
        assert!(err.contains("em uso por outro Dub"), "{err}");
        drop(first);
        assert!(ProjectLock::acquire(dir.path()).is_ok());
    }
}
