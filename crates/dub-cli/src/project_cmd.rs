//! `dub project`: revisar os personagens e as falas de um vídeo já dublado e
//! redublar só o que mudou.

use anyhow::Result;
use clap::{Args, Subcommand};
use dub_core::Progress;
use dub_runtime::{installed_voices, JobEvent, Project, RedubRequest};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Args)]
pub struct ProjectArgs {
    #[command(subcommand)]
    cmd: ProjectCmd,
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Mostra personagens, vozes e as falas que esperam revisão
    Show {
        /// Pasta do projeto (a pasta de trabalho da dublagem, ex.: dub_work/<título>)
        dir: PathBuf,
        /// Lista todas as falas, não só as que esperam revisão
        #[arg(long)]
        lines: bool,
    },
    /// Lista as vozes instaladas que um personagem pode receber
    Voices,
    /// Dá um nome a um personagem (não regenera áudio)
    Rename {
        dir: PathBuf,
        /// Personagem: id (CHAR_001), nome ou número
        character: String,
        name: String,
    },
    /// Troca a voz de um personagem (a redublagem refaz só as falas dele)
    Voice { dir: PathBuf, character: String, voice: String },
    /// Corrige o personagem de uma fala (a redublagem refaz só essa fala)
    Assign {
        dir: PathBuf,
        /// Fala: número (o mesmo da legenda) ou id (SEG_0007)
        line: String,
        character: String,
    },
    /// Marca como conferida uma fala que a identificação deixou em dúvida
    Confirm { dir: PathBuf, line: String },
    /// Troca a tradução de uma fala (a redublagem refaz só essa fala)
    Text { dir: PathBuf, line: String, text: String },
    /// Cria um personagem à mão, para separar uma voz juntada a outra
    Add {
        dir: PathBuf,
        name: String,
        /// Voz do personagem (padrão: a dublagem escolhe)
        #[arg(long)]
        voice: Option<String>,
    },
    /// Calcula o perfil de um personagem. Só redubla com --apply
    Tune {
        dir: PathBuf,
        /// ID, nome ou número do personagem
        character: String,
        /// Retoma o ajuste automático no lugar do perfil
        #[arg(long)]
        reset: bool,
        /// Aplica e redubla em outro arquivo
        #[arg(long)]
        apply: bool,
        /// Exibe a prévia estruturada para automação
        #[arg(long, conflicts_with = "apply")]
        json: bool,
        #[arg(long, requires = "apply")]
        cpu: bool,
    },
    /// Pergunta o que o Dub decidiu sem ter certeza e redubla o que mudar
    Ask {
        dir: PathBuf,
        /// Só mostra as perguntas pendentes, em JSON
        #[arg(long, conflicts_with = "answer")]
        json: bool,
        /// Só mostra as perguntas pendentes, em texto
        #[arg(long, conflicts_with_all = ["answer", "json"])]
        list: bool,
        /// Responde sem perguntar: id=resposta (pode repetir)
        #[arg(long, value_name = "ID=RESPOSTA")]
        answer: Vec<String>,
        /// Grava as respostas e não redubla agora
        #[arg(long)]
        no_redub: bool,
        /// Arquivo de saída (padrão: o mesmo da última dublagem)
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Força CPU
        #[arg(long)]
        cpu: bool,
    },
    /// Lista todos os projetos e quanto cada um ocupa, do maior para o menor
    List {
        /// Abre cada projeto por tipo de arquivo e mostra a pasta dele
        #[arg(long)]
        details: bool,
        /// A lista em JSON, com os tamanhos em bytes
        #[arg(long)]
        json: bool,
    },
    /// Mostra quanto o projeto ocupa no disco, por tipo de arquivo
    Size {
        dir: PathBuf,
        /// Os tamanhos em JSON, em bytes
        #[arg(long)]
        json: bool,
    },
    /// Libera espaço do projeto. Sem --keep, pergunta o que apagar
    Clean {
        dir: PathBuf,
        /// O que manter: adjust (o necessário para ajustar), video (só o vídeo dublado) ou none (nada)
        #[arg(long)]
        keep: Option<dub_runtime::storage::Keep>,
        /// Não pede confirmação para apagar o vídeo dublado
        #[arg(short, long)]
        yes: bool,
    },
    /// Gera o vídeo de novo, sintetizando só as falas que mudaram
    Redub {
        dir: PathBuf,
        /// Arquivo de saída (padrão: o mesmo da última dublagem)
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Força CPU
        #[arg(long)]
        cpu: bool,
    },
}

fn clock(t: f64) -> String {
    format!("{}:{:02}", t as u64 / 60, t as u64 % 60)
}

fn show(p: &Project, all_lines: bool) {
    println!("Projeto: {}  ({})", p.meta.title, p.dir.display());
    if let Some(o) = &p.meta.output {
        println!("Último vídeo: {}", o.display());
    }
    println!("\nPersonagens:");
    for (i, c) in p.summaries().iter().enumerate() {
        let ch = &c.character;
        println!(
            "  {}. {:<10} {:<22} voz: {:<24} {:>3} falas, {:>5.1}s  {}",
            i + 1,
            ch.character_id,
            ch.name,
            ch.voice_id.as_deref().unwrap_or("(a dublagem escolhe)"),
            c.lines,
            c.seconds,
            if c.needs_review > 0 { format!("⚠ {} para revisar", c.needs_review) } else { "✔".into() }
        );
    }
    let name_of = |id: &Option<String>| {
        id.as_ref()
            .and_then(|id| p.characters.iter().find(|c| &c.character_id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "♪ canto".into())
    };
    let pending: Vec<_> = p.lines.iter().filter(|l| l.needs_review()).collect();
    if !pending.is_empty() {
        println!("\nFalas sem certeza do personagem (corrija com `assign` ou aceite com `confirm`):");
    }
    for l in p.lines.iter().filter(|l| all_lines || l.needs_review()) {
        if all_lines && l.segment.index == 0 {
            println!("\nFalas:");
        }
        println!(
            "  {:>3}  {:>5}  {:<18} {}{}",
            l.segment.index + 1,
            clock(l.segment.start),
            name_of(&l.character_id),
            l.segment.target_text.as_deref().unwrap_or(&l.segment.source_text),
            match (l.needs_review(), l.segment.speaker_similarity) {
                (true, Some(s)) => format!("   ⚠ semelhança {s:.2}"),
                (true, None) => "   ⚠ curta demais para medir".into(),
                _ => String::new(),
            }
        );
    }
    if pending.is_empty() && !all_lines {
        println!("\nNenhuma fala esperando revisão. (`--lines` lista todas.)");
    }
}

pub fn run(args: ProjectArgs) -> Result<()> {
    let edit = |dir: &PathBuf, f: &mut dyn FnMut(&mut Project) -> Result<String>| -> Result<()> {
        let _lock = dub_runtime::project::ProjectLock::acquire(dir)?;
        let mut p = Project::load(dir)?;
        let msg = f(&mut p)?;
        p.save()?;
        println!("✔ {msg}");
        Ok(())
    };
    match args.cmd {
        ProjectCmd::Show { dir, lines } => {
            show(&Project::load(&dir)?, lines);
            Ok(())
        }
        ProjectCmd::Voices => {
            for v in installed_voices() {
                println!(
                    "  {:<28} {}",
                    v,
                    if dub_runtime::voices::gender_of(&v) == dub_core::Gender::Female { "♀" } else { "♂" }
                );
            }
            Ok(())
        }
        ProjectCmd::Rename { dir, character, name } => edit(&dir, &mut |p| {
            p.rename(&character, &name)?;
            Ok(format!("personagem renomeado para '{name}' (nenhum áudio precisa ser refeito)"))
        }),
        ProjectCmd::Voice { dir, character, voice } => edit(&dir, &mut |p| {
            p.set_voice(&character, &voice, &installed_voices())?;
            let i = p.find_character(&character)?;
            let n = p.summaries()[i].lines;
            Ok(format!(
                "{} agora fala com '{voice}'; rode `dub project redub` para refazer as {n} falas dele",
                p.characters[i].name
            ))
        }),
        ProjectCmd::Assign { dir, line, character } => edit(&dir, &mut |p| {
            p.assign(&line, &character)?;
            let (l, c) = (p.find_line(&line)?, p.find_character(&character)?);
            Ok(format!(
                "fala {} agora é de {}; rode `dub project redub` para refazê-la",
                p.lines[l].segment.index + 1,
                p.characters[c].name
            ))
        }),
        ProjectCmd::Confirm { dir, line } => edit(&dir, &mut |p| {
            p.confirm(&line)?;
            Ok("fala conferida".into())
        }),
        ProjectCmd::Text { dir, line, text } => edit(&dir, &mut |p| {
            p.set_text(&line, &text)?;
            Ok("tradução trocada; rode `dub project redub` para refazer essa fala".into())
        }),
        ProjectCmd::Add { dir, name, voice } => edit(&dir, &mut |p| {
            let id = p.add_character(&name, voice.as_deref(), &installed_voices())?;
            Ok(format!("personagem {id} ({name}) criado; use `dub project assign` para dar falas a ele"))
        }),
        ProjectCmd::Tune { dir, character, reset, apply, json, cpu } => {
            let preview = dub_runtime::tuning::preview(&dir, &character, reset)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&preview)?);
                return Ok(());
            }
            if let Some(t) = preview.change.profile {
                println!("{} · {} de {} falas usadas", preview.name, preview.used, preview.total);
                if let (Some(a), Some(b)) = (preview.original_hz, preview.synthetic_hz) {
                    println!("Mediana original {a:.1} Hz · síntese antes dos efeitos {b:.1} Hz");
                }
                println!(
                    "Tom {:+.2} semitons · graves {:+.2} dB · inclinação {:+.2} · velocidade {:+.1}% (sujeita ao encaixe)",
                    t.semitones,
                    t.bass_db,
                    t.tilt,
                    (t.speed - 1.0) * 100.0
                );
                if !preview.separated {
                    eprintln!("A referência contém o fundo da cena. Confira a sugestão.");
                }
            } else {
                println!("{} · restaurar ajuste automático", preview.name);
            }
            if !apply {
                println!("Prévia. Acrescente --apply para redublar em novo arquivo.");
                return Ok(());
            }
            redub(RedubRequest { project: dir, output: None, force_cpu: cpu }, Some(preview.change))
        }
        ProjectCmd::List { details, json } => crate::storage_cmd::list(details, json),
        ProjectCmd::Size { dir, json } => crate::storage_cmd::size(&dir, json),
        ProjectCmd::Clean { dir, keep, yes } => crate::storage_cmd::clean(&dir, keep, yes),
        ProjectCmd::Ask { dir, json, list, answer, no_redub, out, cpu } => {
            if json || list {
                return crate::ask_cmd::show(&dir, json);
            }
            let changed =
                if answer.is_empty() { crate::ask_cmd::interactive(&dir)? } else { crate::ask_cmd::apply(&dir, &answer)? };
            after_answers(RedubRequest { project: dir, output: out, force_cpu: cpu }, changed, no_redub)
        }
        ProjectCmd::Redub { dir, out, cpu } => redub(RedubRequest { project: dir, output: out, force_cpu: cpu }, None),
    }
}

/// Depois das respostas: redubla só se alguma mudou o áudio.
pub fn after_answers(req: RedubRequest, changed: usize, no_redub: bool) -> Result<()> {
    if changed == 0 {
        eprintln!("✔ nenhuma resposta mudou a dublagem: o vídeo continua como está");
        return Ok(());
    }
    if no_redub {
        eprintln!("✔ respostas gravadas ({changed} mudam a dublagem); rode `dub project redub` para refazer as falas");
        return Ok(());
    }
    eprintln!("▶ as respostas mudam a dublagem ({changed}): refazendo só as falas afetadas…");
    redub(req, None)
}

fn redub(req: RedubRequest, change: Option<dub_runtime::tuning::Change>) -> Result<()> {
    let (tx, rx) = crossbeam_channel::unbounded::<Progress>();
    let ui = std::thread::spawn(move || crate::progress_ui(rx));
    let result = dub_runtime::job::redub_with_change(&req, change.as_ref(), Arc::new(AtomicBool::new(false)), |ev| match ev {
        JobEvent::Status { message } => eprintln!("▶ {message}…"),
        JobEvent::Opened { title, .. } => eprintln!("▶ projeto: {title}"),
        JobEvent::Progress(p) => {
            let _ = tx.send(p);
        }
        _ => {}
    });
    drop(tx);
    let _ = ui.join();
    let r = result?;
    eprintln!("\n✔ pronto em {}m{:02}s", r.elapsed_secs / 60, r.elapsed_secs % 60);
    eprintln!("  vídeo:   {}", r.video.display());
    eprintln!("  falas:   {} geradas de novo, {} reaproveitadas (nada mudou nelas)", r.synthesized_segments, r.reused_segments);
    Ok(())
}
