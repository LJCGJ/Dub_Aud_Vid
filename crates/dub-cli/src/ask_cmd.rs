//! Modo Manual: as decisões em que o Dub não teve certeza viram perguntas.
//!
//! As perguntas e o efeito de cada resposta vêm de `dub_runtime::doubts`, o
//! mesmo módulo que o aplicativo usa. Aqui fica só a conversa no terminal:
//! menu com as setas, tocar os trechos para decidir de ouvido e redublar as
//! falas que as respostas mudaram.
use anyhow::{bail, Context, Result};
use dialoguer::{theme::ColorfulTheme, Select};
use dub_core::AudioBuffer;
use dub_runtime::doubts::{self, Clip, Doubt};
use dub_runtime::Project;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Quem decide quando o Dub não tem certeza.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum Decisions {
    /// O Dub decide sozinho.
    #[default]
    Auto,
    /// O Dub dubla e depois pergunta o que ficou em dúvida.
    Manual,
}

impl std::fmt::Display for Decisions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if *self == Decisions::Manual { "manual" } else { "auto" })
    }
}

fn clock(t: f64) -> String {
    format!("{}:{:02}", t as u64 / 60, t as u64 % 60)
}

/// Grava o trecho do áudio original em `<projeto>/duvidas/` e devolve o
/// caminho. Meio décimo de segundo de folga de cada lado, para a fala não
/// começar cortada.
fn write_clip(dir: &Path, source: &AudioBuffer, clip: &Clip) -> Result<PathBuf> {
    let folder = dir.join("duvidas");
    std::fs::create_dir_all(&folder).with_context(|| format!("criar {}", folder.display()))?;
    let path = folder.join(format!("trecho_{:07}_{:07}.wav", (clip.start * 1000.0) as u64, (clip.end * 1000.0) as u64));
    if !path.is_file() {
        source.slice_seconds((clip.start - 0.05).max(0.0), clip.end + 0.05).write_wav(&path)?;
    }
    Ok(path)
}

fn runs(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Toca um WAV pela saída de som do computador, com o tocador que o próprio
/// sistema já tem (nenhuma biblioteca de áudio entra no Dub). Devolve `false`
/// quando nenhum tocador funcionou. `DUB_PLAYER` troca o comando.
pub fn play(path: &Path) -> bool {
    let file = path.to_string_lossy();
    if let Ok(custom) = std::env::var("DUB_PLAYER") {
        return !custom.trim().is_empty() && runs(custom.trim(), &[&file]);
    }
    if cfg!(windows) {
        // Aspas simples dobradas: é assim que o PowerShell escapa.
        let script = format!("(New-Object System.Media.SoundPlayer '{}').PlaySync()", file.replace('\'', "''"));
        runs("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script])
    } else if cfg!(target_os = "macos") {
        runs("afplay", &[&file])
    } else {
        runs("paplay", &[&file])
            || runs("pw-play", &[&file])
            || runs("aplay", &["-q", &file])
            || runs("ffplay", &["-nodisp", "-autoexit", "-loglevel", "quiet", &file])
    }
}

/// Reserva para quando não dá para tocar no terminal: abre o arquivo no
/// tocador padrão do sistema.
fn open_in_default_player(path: &Path) -> bool {
    let file = path.to_string_lossy();
    if cfg!(windows) {
        runs("cmd", &["/C", "start", "", &file])
    } else if cfg!(target_os = "macos") {
        runs("open", &[&file])
    } else {
        runs("xdg-open", &[&file])
    }
}

fn listen(dir: &Path, source: &Option<AudioBuffer>, clip: &Clip) {
    let Some(source) = source else {
        eprintln!("  (o áudio do projeto não foi encontrado: não dá para ouvir)");
        return;
    };
    match write_clip(dir, source, clip) {
        Ok(path) => {
            eprintln!("  tocando: {}", clip.label);
            if !play(&path) && !open_in_default_player(&path) {
                eprintln!("  não consegui tocar neste terminal. O trecho está em:\n  {}", path.display());
            }
        }
        Err(e) => eprintln!("  não consegui gravar o trecho: {e:#}"),
    }
}

/// Uma linha do menu de uma pergunta.
enum Item {
    Listen(usize),
    Choose(usize),
    Rest,
}

fn short(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// As linhas do menu: primeiro o que dá para ouvir, depois as respostas, por
/// fim a saída. Devolve também onde fica "ouvir esta fala" e onde fica o
/// palpite do Dub: o cursor começa na primeira e vai para a segunda depois
/// que a pessoa ouve alguma coisa.
fn menu(d: &Doubt) -> (Vec<String>, Vec<Item>, usize) {
    let mut labels = Vec::new();
    let mut items = Vec::new();
    for (i, c) in d.clips.iter().enumerate() {
        // O texto da primeira já está impresso acima do menu.
        labels.push(if i == 0 {
            format!("[Ouvir]  {}", c.label)
        } else {
            format!("[Ouvir]  {} — \"{}\"", c.label, short(&c.text, 36))
        });
        items.push(Item::Listen(i));
    }
    let mut guess = labels.len();
    for (i, c) in d.choices.iter().enumerate() {
        if c.id == d.guess {
            guess = labels.len();
            labels.push(format!("→ {}  (escolha atual do Dub)", c.label));
        } else {
            labels.push(format!("→ {}", c.label));
        }
        items.push(Item::Choose(i));
    }
    labels.push("× Deixar o Dub decidir o resto".into());
    items.push(Item::Rest);
    (labels, items, guess)
}

/// Pergunta no terminal o que ficou em dúvida e grava as respostas.
/// Devolve quantas respostas mudaram o áudio.
pub fn interactive(dir: &Path) -> Result<usize> {
    if !dialoguer::console::user_attended() {
        bail!("sem terminal interativo: use `dub project ask <pasta> --json` para ver as perguntas e `--answer id=resposta` para responder");
    }
    let _lock = dub_runtime::project::ProjectLock::acquire(dir)?;
    dub_runtime::storage::ready(dir)?;
    let mut p = Project::load(dir)?;
    let mut pending: Vec<String> = doubts::doubts(&p).into_iter().map(|d| d.id).collect();
    if pending.is_empty() {
        eprintln!("O Dub não ficou em dúvida em nenhuma decisão deste vídeo.");
        return Ok(0);
    }
    let source = AudioBuffer::read_wav(p.audio_hq().unwrap_or_else(|| p.audio())).ok();
    let voices = doubts::installed_voices_by_gender();
    let theme = ColorfulTheme::default();
    eprintln!("\nO Dub ficou em dúvida em {} decisões. Use ↑/↓ e Enter; dá para ouvir antes de responder.", pending.len());
    let mut changed = 0;
    let mut asked = 0;
    let mut n = 0;
    'questions: while n < pending.len() {
        // Uma resposta pode desfazer outra pergunta (tirar uma fala, por exemplo):
        // a contagem mostra só as que ainda valem.
        let now = doubts::doubts(&p);
        let id = pending[n].clone();
        n += 1;
        let Some(d) = now.iter().find(|d| d.id == id).cloned() else { continue };
        let left = pending[n..].iter().filter(|id| now.iter().any(|d| &d.id == *id)).count();
        asked += 1;
        eprintln!("\nPergunta {} de {} · {}", asked, asked + left, clock(d.at));
        if let Some(context) = &d.context {
            eprintln!("  {context}");
        }
        if let Some(c) = d.clips.first() {
            eprintln!("  \"{}\"", c.text);
        }
        eprintln!("  {}", d.detail);
        let (labels, items, guess) = menu(&d);
        // Começa em "ouvir esta fala"; depois de ouvir, vai para o palpite.
        let mut cursor = 0;
        loop {
            let pick = Select::with_theme(&theme).with_prompt(&d.question).items(&labels).default(cursor).interact()?;
            match items[pick] {
                Item::Listen(i) => {
                    listen(dir, &source, &d.clips[i]);
                    cursor = guess;
                }
                Item::Choose(i) => {
                    if doubts::answer(&mut p, &d.id, &d.choices[i].id, &voices)? {
                        changed += 1;
                    }
                    p.save()?;
                    // Uma resposta também pode criar uma pergunta nova: ela
                    // entra no fim da fila, em vez de ficar esquecida.
                    for fresh in doubts::doubts(&p) {
                        if !pending.contains(&fresh.id) {
                            pending.push(fresh.id);
                        }
                    }
                    break;
                }
                Item::Rest => break 'questions,
            }
        }
    }
    Ok(changed)
}

/// Responde sem perguntar: `id=resposta`, como em `speaker:SEG_0015=new`.
/// Devolve quantas respostas mudaram o áudio.
pub fn apply(dir: &Path, answers: &[String]) -> Result<usize> {
    let _lock = dub_runtime::project::ProjectLock::acquire(dir)?;
    let mut p = Project::load(dir)?;
    let voices = doubts::installed_voices_by_gender();
    let mut changed = 0;
    for a in answers {
        let (id, choice) = a.rsplit_once('=').with_context(|| format!("resposta '{a}' fora do formato id=resposta"))?;
        if doubts::answer(&mut p, id.trim(), choice.trim(), &voices)? {
            changed += 1;
        }
    }
    p.save()?;
    Ok(changed)
}

/// Mostra as perguntas pendentes, em texto ou JSON.
pub fn show(dir: &Path, json: bool) -> Result<()> {
    let list = doubts::doubts(&Project::load(dir)?);
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
        return Ok(());
    }
    if list.is_empty() {
        println!("Nenhuma decisão em dúvida.");
    }
    for d in &list {
        println!("{}  {}  {}", clock(d.at), d.id, d.question);
        if let Some(c) = d.clips.first() {
            println!("      \"{}\"", c.text);
        }
        for c in &d.choices {
            println!("      {} {} = {}", if c.id == d.guess { "●" } else { "○" }, c.id, c.label);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dub_runtime::doubts::{Choice, DoubtKind};

    #[test]
    fn o_menu_separa_ouvir_de_responder_e_marca_o_palpite() {
        let clip = |label: &str, text: &str| Clip { label: label.into(), text: text.into(), start: 1.0, end: 2.0 };
        let d = Doubt {
            id: "speaker:SEG_0003".into(),
            kind: DoubtKind::Speaker,
            question: "De quem é esta fala?".into(),
            detail: String::new(),
            context: None,
            at: 1.0,
            clips: vec![
                clip("Esta fala · 0:01", "Não é minha culpa."),
                clip("Personagem 1 · 0:00", "Olha, Celia, temos que seguir nossas paixões."),
            ],
            choices: vec![
                Choice { id: "char:CHAR_001".into(), label: "Fala de Personagem 1".into() },
                Choice { id: "new".into(), label: "É outra pessoa (criar voz nova)".into() },
            ],
            guess: "char:CHAR_001".into(),
        };
        let (labels, items, guess) = menu(&d);
        assert_eq!(labels.len(), 5);
        assert_eq!(labels[0], "[Ouvir]  Esta fala · 0:01");
        assert_eq!(labels[1], "[Ouvir]  Personagem 1 · 0:00 — \"Olha, Celia, temos que seguir nossa…\"");
        assert_eq!(guess, 2);
        assert_eq!(labels[2], "→ Fala de Personagem 1  (escolha atual do Dub)");
        assert_eq!(labels[4], "× Deixar o Dub decidir o resto");
        assert!(matches!(items[4], Item::Rest) && matches!(items[3], Item::Choose(1)) && matches!(items[1], Item::Listen(1)));
    }

    #[test]
    fn o_trecho_e_gravado_uma_vez_com_folga_e_o_tocador_pode_ser_trocado() {
        let dir = std::env::temp_dir().join(format!("dub-ask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = AudioBuffer::new(16_000, vec![0.1; 16_000 * 10]);
        let clip = Clip { label: "x".into(), text: "t".into(), start: 2.0, end: 3.0 };
        let path = write_clip(&dir, &source, &clip).unwrap();
        let written = AudioBuffer::read_wav(&path).unwrap();
        assert!((written.duration() - 1.1).abs() < 0.01, "{}", written.duration());
        assert_eq!(write_clip(&dir, &source, &clip).unwrap(), path);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
