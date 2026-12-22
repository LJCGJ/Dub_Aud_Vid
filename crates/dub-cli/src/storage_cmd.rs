//! `dub project size` e `dub project clean`: quanto um projeto ocupa e a
//! limpeza dele, com as setas ou por opção.

use anyhow::{bail, Result};
use dialoguer::{theme::ColorfulTheme, Confirm, Select};
use dub_runtime::storage::{self, human, Keep, Usage};
use std::path::Path;

fn rows(u: &Usage) -> Vec<(&'static str, u64)> {
    vec![
        ("Vídeo dublado", u.result),
        ("Necessário para ajustar depois", u.needed),
        ("Áudios que podem ser refeitos", u.rebuildable),
        ("Vídeo original baixado", u.download),
    ]
}

fn print(u: &Usage) {
    let note = if u.video_only {
        "  (só o vídeo dublado)"
    } else if u.compact {
        "  (já compactado)"
    } else {
        ""
    };
    println!("{} — ocupando {}{note}", u.title, human(u.total()));
    for (name, bytes) in rows(u).into_iter().filter(|(_, b)| *b > 0) {
        println!("    {name:<32} {:>8}", human(bytes));
    }
}

fn minutes(seconds: f64) -> String {
    if seconds < 90.0 {
        format!("{:.0} s", seconds)
    } else {
        format!("{:.0} min", seconds / 60.0)
    }
}

/// `dub project list`: todos os projetos, do maior para o menor.
pub fn list(details: bool, json: bool) -> Result<()> {
    let all = storage::projects();
    if json {
        println!("{}", serde_json::to_string_pretty(&all)?);
        return Ok(());
    }
    if all.is_empty() {
        println!("Nenhum projeto encontrado. Um projeto é criado quando você dubla um vídeo.");
        return Ok(());
    }
    let total: u64 = all.iter().map(Usage::total).sum();
    let noun = if all.len() == 1 { "projeto" } else { "projetos" };
    println!("{} {noun} ocupando {}\n", all.len(), human(total));
    let width = all.iter().map(|u| u.title.chars().count()).max().unwrap_or(0).min(40);
    for u in &all {
        let title: String = u.title.chars().take(40).collect();
        let note = if u.video_only {
            "   (só o vídeo dublado)"
        } else if u.compact {
            "   (compactado)"
        } else {
            ""
        };
        let time = if u.seconds > 0.0 { minutes(u.seconds) } else { String::new() };
        println!("  {title:<width$}  {time:>7}  {:>8}{note}", human(u.total()));
        if details {
            for (name, bytes) in rows(u).into_iter().filter(|(_, b)| *b > 0) {
                println!("      {name:<32} {:>8}", human(bytes));
            }
            println!("      {}", u.dir.display());
        }
    }
    Ok(())
}

pub fn size(dir: &Path, json: bool) -> Result<()> {
    let u = storage::measure(dir)?;
    if !u.video_only {
        storage::remember(dir);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&u)?);
    } else {
        print(&u);
    }
    Ok(())
}

/// As limpezas que ainda liberam alguma coisa neste projeto, com o texto do
/// menu: o que sai e o que se perde.
fn choices(u: &Usage) -> Vec<(Keep, String)> {
    let mut list = Vec::new();
    if !u.video_only && u.frees(Keep::Adjust) > 0 {
        let about = if u.compact { "libera" } else { "libera cerca de" };
        list.push((
            Keep::Adjust,
            format!(
                "Manter só o necessário para ajustar (recomendado)\n      {about} {} · ainda dá para trocar vozes e corrigir falas",
                human(u.frees(Keep::Adjust))
            ),
        ));
    }
    if !u.video_only && u.result > 0 {
        list.push((
            Keep::Video,
            format!(
                "Ficar só com o vídeo dublado\n      libera {} · para ajustar, só dublando de novo",
                human(u.frees(Keep::Video))
            ),
        ));
    }
    list.push((
        Keep::None,
        format!("Apagar tudo, inclusive o vídeo dublado\n      libera {} · não tem volta", human(u.frees(Keep::None))),
    ));
    list
}

pub fn clean(dir: &Path, keep: Option<Keep>, yes: bool) -> Result<()> {
    let u = storage::measure(dir)?;
    let attended = dialoguer::console::user_attended();
    let keep = match keep {
        Some(k) => k,
        None if !attended => bail!("diga o que manter: --keep adjust, --keep video ou --keep none"),
        None => {
            print(&u);
            println!();
            let options = choices(&u);
            let mut labels: Vec<&str> = options.iter().map(|(_, l)| l.as_str()).collect();
            labels.push("Cancelar");
            let pick = Select::with_theme(&ColorfulTheme::default())
                .with_prompt("O que apagar?")
                .items(&labels)
                .default(0)
                .interact()?;
            match options.get(pick) {
                Some((k, _)) => *k,
                None => {
                    println!("Nada foi apagado.");
                    return Ok(());
                }
            }
        }
    };
    // Apagar o vídeo dublado destrói o resultado: pede confirmação sempre que
    // há alguém para responder, e exige --yes quando não há.
    if keep == Keep::None && !yes {
        if !attended {
            bail!("--keep none apaga também o vídeo dublado: confirme com --yes");
        }
        let ok = Confirm::with_theme(&ColorfulTheme::default())
            .with_prompt("Apagar também o vídeo dublado? Não tem volta")
            .default(false)
            .interact()?;
        if !ok {
            println!("Nada foi apagado.");
            return Ok(());
        }
    }
    let ff = dub_runtime::Ffmpeg::locate()?;
    let done = storage::clean(dir, keep, &ff)?;
    if done.freed == 0 {
        println!("Não havia o que liberar com essa opção.");
    } else if done.left == 0 {
        println!("✔ {} liberados. O projeto foi apagado.", human(done.freed));
    } else {
        println!("✔ {} liberados. O projeto agora ocupa {}.", human(done.freed), human(done.left));
    }
    Ok(())
}
