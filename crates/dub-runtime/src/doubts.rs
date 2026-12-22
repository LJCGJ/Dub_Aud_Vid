//! As decisões em que a dublagem automática não teve certeza, como
//! perguntas que uma pessoa responde.
//!
//! No modo Automático o Dub decide sozinho e segue. No modo Manual ele dubla
//! do mesmo jeito e depois pergunta: [`doubts`] lista o que ficou em dúvida
//! (com o palpite que ele usou) e [`answer`] grava cada resposta no projeto.
//! A redublagem refaz só as falas que a resposta mudou. O aplicativo e a CLI
//! usam este mesmo módulo; só a forma de perguntar muda.
use crate::project::Project;
use anyhow::{bail, Context, Result};
use dub_core::{Gender, SpeakerStatus};
use serde::Serialize;

/// Abaixo disso a leitura "voz de homem ou de mulher" fica no meio da escala.
/// É a mesma margem de `dub_native::gender_axis::MARGIN`, repetida aqui
/// porque este módulo também compila sem as engines nativas.
const GENDER_MARGIN: f32 = 0.05;
/// Duas falas iguais só contam como repetição suspeita se vierem coladas.
const REPEAT_GAP_SECS: f64 = 2.0;
/// Uma fala só "continua a frase" da anterior se vier logo depois. É o mesmo
/// limite que a identificação de personagens usa (`speaker.rs`).
const SAME_SENTENCE_SECS: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DoubtKind {
    /// De quem é esta fala?
    Speaker,
    /// A voz do personagem é de homem ou de mulher?
    Gender,
    /// A fala repetida é do ator ou erro do reconhecimento?
    Repeat,
}

/// Um trecho do áudio original para a pessoa ouvir antes de responder.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Clip {
    pub label: String,
    pub text: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Doubt {
    /// Estável entre chamadas: `speaker:SEG_0007`, `gender:CHAR_003`…
    pub id: String,
    pub kind: DoubtKind,
    pub question: String,
    pub detail: String,
    /// A fala anterior, para situar a pessoa na cena.
    pub context: Option<String>,
    /// Instante da fala no vídeo, em segundos.
    pub at: f64,
    pub clips: Vec<Clip>,
    pub choices: Vec<Choice>,
    /// O que o Dub usou (e mantém, se ninguém responder).
    pub guess: String,
}

fn clock(t: f64) -> String {
    format!("{}:{:02}", (t / 60.0) as u32, (t % 60.0) as u32)
}

fn normalized(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn spoken(l: &crate::project::Line) -> String {
    l.segment.target_text.clone().unwrap_or_else(|| l.segment.source_text.clone())
}

impl Project {
    fn lines_of<'a>(&'a self, character_id: &'a str) -> impl Iterator<Item = &'a crate::project::Line> + 'a {
        self.lines.iter().filter(move |l| l.character_id.as_deref() == Some(character_id))
    }

    /// A amostra de um personagem para comparar de ouvido: a fala mais longa
    /// dele, de preferência uma em que a identificação teve certeza (ou que
    /// alguém conferiu).
    fn sample_of(&self, character_id: &str, except: &[&str]) -> Option<Clip> {
        let c = self.characters.iter().find(|c| c.character_id == character_id)?;
        let secs = |l: &crate::project::Line| l.segment.end - l.segment.start;
        self.lines_of(character_id)
            .filter(|l| !except.contains(&l.segment_id.as_str()) && !l.segment.is_singing())
            .max_by(|a, b| {
                (!a.needs_review(), secs(a)).partial_cmp(&(!b.needs_review(), secs(b))).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|l| Clip {
                label: format!("{} · {}", c.name, clock(l.segment.start)),
                text: spoken(l),
                start: l.segment.start,
                end: l.segment.end,
            })
    }

    /// A fala em que o Dub não achou ninguém parecido. As que só ficaram
    /// "sem certeza" não viram pergunta: são muitas e quase sempre estão
    /// certas, e continuam na lista de revisão do projeto.
    fn in_doubt(&self, i: usize) -> bool {
        let l = &self.lines[i];
        l.needs_review() && !l.segment.is_singing() && l.segment.speaker_status == Some(SpeakerStatus::Unknown)
    }

    /// Esta fala continua a frase da anterior (que terminou sem ponto), com o
    /// mesmo personagem e a mesma dúvida: as duas são uma pergunta só.
    fn continues_doubt(&self, i: usize) -> bool {
        let Some(prev) = i.checked_sub(1) else { return false };
        let open = !matches!(self.lines[prev].segment.source_text.trim_end().chars().last(), Some('.' | '!' | '?' | '…'));
        open && self.lines[i].segment.start - self.lines[prev].segment.end < SAME_SENTENCE_SECS
            && self.in_doubt(prev)
            && self.in_doubt(i)
            && self.lines[prev].character_id == self.lines[i].character_id
    }
}

/// Corta um texto para caber num rótulo.
fn short(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

impl Project {
    /// O personagem dito de um jeito que dá para reconhecer sem decorar o
    /// número: `Personagem 2 (voz masculina · "Olha, Celia, temos que…")`.
    fn describe(&self, c: &crate::project::Character, sample: Option<&Clip>) -> String {
        let voice = match c.gender {
            Some(Gender::Male) => Some("voz masculina".to_string()),
            Some(Gender::Female) => Some("voz feminina".to_string()),
            None => None,
        };
        let quote = sample.map(|s| format!("\"{}\"", short(&s.text, 34)));
        let parts: Vec<String> = voice.into_iter().chain(quote).collect();
        if parts.is_empty() {
            c.name.clone()
        } else {
            format!("{} ({})", c.name, parts.join(" · "))
        }
    }

    /// A fala imediatamente anterior, como contexto: num diálogo, ler o que
    /// veio antes quase sempre diz quem respondeu.
    fn before(&self, i: usize) -> Option<String> {
        let prev = &self.lines[i.checked_sub(1)?];
        let who = prev
            .character_id
            .as_deref()
            .and_then(|id| self.characters.iter().find(|c| c.character_id == id))
            .map(|c| format!(" · {}", c.name))
            .unwrap_or_default();
        Some(format!("Logo antes ({}{who}): \"{}\"", clock(prev.segment.start), short(&spoken(prev), 70)))
    }
}

/// O que o Dub decidiu sem ter certeza.
///
/// Ordem: primeiro o que resolve mais de uma vez só (falas repetidas, que
/// podem desfazer outras perguntas, e o gênero de quem tem várias falas),
/// depois "de quem é a fala" na ordem do vídeo, e por fim o gênero de quem
/// tem uma fala só, que a pergunta anterior pode ter desfeito.
pub fn doubts(p: &Project) -> Vec<Doubt> {
    let mut out: Vec<(u8, Doubt)> = Vec::new();

    // De quem é a fala.
    for (i, l) in p.lines.iter().enumerate() {
        if !p.in_doubt(i) || p.continues_doubt(i) {
            continue;
        }
        // As falas seguintes que continuam a mesma frase entram junto.
        let last = (i + 1..p.lines.len()).take_while(|j| p.continues_doubt(*j)).last().unwrap_or(i);
        let group: Vec<&str> = p.lines[i..=last].iter().map(|x| x.segment_id.as_str()).collect();
        let text = p.lines[i..=last].iter().map(spoken).collect::<Vec<_>>().join(" ");
        let Some(current) = l.character_id.as_deref().and_then(|id| p.characters.iter().find(|c| c.character_id == id)) else {
            continue;
        };
        let alone = p.lines_of(&current.character_id).count() == group.len();
        let mut clips = vec![Clip {
            label: format!("Esta fala · {}", clock(l.segment.start)),
            text,
            start: l.segment.start,
            end: p.lines[last].segment.end,
        }];
        let mut choices = Vec::new();
        for c in &p.characters {
            let own = c.character_id == current.character_id;
            if own && alone {
                choices.push(Choice {
                    id: format!("char:{}", c.character_id),
                    label: "Manter como voz separada (só esta fala)".into(),
                });
                continue;
            }
            // Só entra como opção quem tem uma fala para comparar de ouvido.
            let sample = p.sample_of(&c.character_id, &group);
            if sample.is_none() && !own {
                continue;
            }
            choices.push(Choice {
                id: format!("char:{}", c.character_id),
                label: format!("Fala de {}", p.describe(c, sample.as_ref())),
            });
            clips.extend(sample);
        }
        if !alone {
            choices.push(Choice { id: "new".into(), label: "É outra pessoa (criar voz nova)".into() });
        }
        out.push((
            2,
            Doubt {
                id: format!("speaker:{}", l.segment_id),
                kind: DoubtKind::Speaker,
                question: "De quem é esta fala?".into(),
                detail: if alone {
                    "Esta voz não parece com a de ninguém no vídeo. Por enquanto, o Dub criou um personagem só para ela.".into()
                } else {
                    format!("Esta voz ficou diferente das outras. Por enquanto, o Dub usou a voz de {}.", current.name)
                },
                context: p.before(i),
                at: l.segment.start,
                clips,
                choices,
                guess: format!("char:{}", current.character_id),
            },
        ));
    }

    // Voz de homem ou de mulher.
    for c in p.characters.iter().filter(|c| !c.gender_reviewed) {
        let Some(gender) = c.gender else { continue };
        let scores: Vec<f32> = p.lines_of(&c.character_id).filter_map(|l| l.segment.voice_gender).collect();
        if scores.is_empty() || scores.iter().any(|s| s.abs() >= GENDER_MARGIN) {
            continue;
        }
        let Some(longest) = p
            .lines_of(&c.character_id)
            .filter(|l| !l.segment.is_singing())
            .max_by(|a, b| (a.segment.end - a.segment.start).total_cmp(&(b.segment.end - b.segment.start)))
        else {
            continue;
        };
        let many = p.lines_of(&c.character_id).count() > 1;
        out.push((
            if many { 1 } else { 3 },
            Doubt {
                id: format!("gender:{}", c.character_id),
                kind: DoubtKind::Gender,
                question: format!("A voz de {} é de homem ou de mulher?", c.name),
                detail:
                    "Não deu para saber pelo som se esta voz é masculina ou feminina. Ouça para escolher a voz certa na dublagem."
                        .into(),
                context: None,
                at: longest.segment.start,
                clips: vec![Clip {
                    label: format!("{} · {}", c.name, clock(longest.segment.start)),
                    text: spoken(longest),
                    start: longest.segment.start,
                    end: longest.segment.end,
                }],
                choices: vec![
                    Choice { id: "male".into(), label: "Voz de homem".into() },
                    Choice { id: "female".into(), label: "Voz de mulher".into() },
                ],
                guess: if gender == Gender::Male { "male" } else { "female" }.into(),
            },
        ));
    }

    // Fala repetida.
    for pair in p.lines.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let same = !normalized(&a.segment.source_text).is_empty()
            && normalized(&a.segment.source_text) == normalized(&b.segment.source_text);
        if !same
            || (a.repeat_ok && b.repeat_ok)
            || a.segment.is_singing()
            || b.segment.is_singing()
            || b.segment.start - a.segment.end >= REPEAT_GAP_SECS
        {
            continue;
        }
        let clip = |l: &crate::project::Line, which: &str| Clip {
            label: format!("{which} vez · {}", clock(l.segment.start)),
            text: spoken(l),
            start: l.segment.start,
            end: l.segment.end,
        };
        out.push((
            0,
            Doubt {
                id: format!("repeat:{}", b.segment_id),
                kind: DoubtKind::Repeat,
                question: "Esta fala acontece duas vezes no áudio original?".into(),
                detail: format!(
                    "O Dub encontrou \"{}\" duas vezes seguidas, mas às vezes ele repete uma fala sem querer. Ouça os dois trechos para confirmar.",
                    short(&spoken(a), 60)
                ),
                context: None,
                at: a.segment.start,
                clips: vec![clip(a, "1ª"), clip(b, "2ª")],
                choices: vec![
                    Choice { id: "keep".into(), label: "Sim, manter as duas".into() },
                    Choice { id: "drop_first".into(), label: format!("Não, apagar a 1ª ({})", clock(a.segment.start)) },
                    Choice { id: "drop_second".into(), label: format!("Não, apagar a 2ª ({})", clock(b.segment.start)) },
                ],
                guess: "keep".into(),
            },
        ));
    }

    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.at.total_cmp(&b.1.at)));
    out.into_iter().map(|(_, d)| d).collect()
}

/// Grava a resposta de uma pergunta no projeto. Devolve `true` quando ela
/// muda o áudio (é preciso redublar) e `false` quando só confirma o palpite.
///
/// `voices` são as vozes instaladas com o gênero de cada uma, na ordem de
/// preferência; servem para trocar a voz quando a resposta muda o gênero.
pub fn answer(p: &mut Project, doubt: &str, choice: &str, voices: &[(String, Gender)]) -> Result<bool> {
    let current = doubts(p);
    let d = current
        .iter()
        .find(|d| d.id == doubt)
        .with_context(|| format!("pergunta '{doubt}' não existe (ou já foi respondida)"))?;
    if !d.choices.iter().any(|c| c.id == choice) {
        bail!(
            "resposta '{choice}' não vale para '{doubt}'; opções: {}",
            d.choices.iter().map(|c| c.id.as_str()).collect::<Vec<_>>().join(", ")
        );
    }
    let changed = choice != d.guess;
    let (kind, target) = doubt.split_once(':').context("id de pergunta inválido")?;
    match kind {
        "speaker" => {
            let first = p.find_line(target)?;
            let before = p.lines[first].character_id.clone();
            // As falas que continuam a mesma frase recebem a mesma resposta.
            let rest: Vec<String> =
                (first + 1..p.lines.len()).take_while(|j| p.continues_doubt(*j)).map(|j| p.lines[j].segment_id.clone()).collect();
            if let Some(id) = choice.strip_prefix("char:") {
                p.assign(target, id)?;
                for line in &rest {
                    p.assign(line, id)?;
                }
            } else {
                let n = (1..).find(|n| !p.characters.iter().any(|c| c.name == format!("Personagem {n}"))).unwrap_or(1);
                let id = p.add_character(&format!("Personagem {n}"), None, &[])?;
                let l = p.find_line(target)?;
                let (gender, f0) = (p.lines[l].segment.gender, p.lines[l].segment.f0_hz);
                if let Some(c) = p.characters.iter_mut().find(|c| c.character_id == id) {
                    c.gender = gender;
                    c.f0_hz = f0;
                }
                p.assign(target, &id)?;
                for line in &rest {
                    p.assign(line, &id)?;
                }
            }
            // O personagem que só existia por causa desta fala sai do elenco.
            if let Some(old) = before {
                if p.lines_of(&old).count() == 0 {
                    p.characters.retain(|c| c.character_id != old);
                }
            }
        }
        "gender" => {
            let gender = if choice == "male" { Gender::Male } else { Gender::Female };
            let i = p.find_character(target)?;
            p.characters[i].gender_reviewed = true;
            if changed {
                let id = p.characters[i].character_id.clone();
                p.characters[i].gender = Some(gender);
                p.characters[i].tuning = None;
                // A tradução foi concordada com o gênero antigo ("obrigada"):
                // refaz a concordância para o novo.
                let lang = p.meta.request.target_lang.clone();
                for l in p.lines.iter_mut().filter(|l| l.character_id.as_deref() == Some(id.as_str())) {
                    l.segment.gender = Some(gender);
                    if let Some(text) = l.segment.target_text.as_deref() {
                        l.segment.target_text = Some(dub_core::agreement::first_person(text, Some(gender), &lang));
                    }
                    l.pending_audio = true;
                }
                // Uma voz do outro gênero que ninguém mais usa; se todas têm
                // dono, a primeira; sem nenhuma instalada, a dublagem escolhe.
                let taken = |v: &str| p.characters.iter().any(|c| c.character_id != id && c.voice_id.as_deref() == Some(v));
                let of_gender: Vec<&String> = voices.iter().filter(|(_, g)| *g == gender).map(|(v, _)| v).collect();
                let pick = of_gender.iter().find(|v| !taken(v)).or(of_gender.first()).map(|v| v.to_string());
                p.characters[i].voice_id = pick;
            }
        }
        "repeat" => {
            let second = p.find_line(target)?;
            let first = second.checked_sub(1).context("fala repetida sem a anterior")?;
            match choice {
                "keep" => {
                    p.lines[first].repeat_ok = true;
                    p.lines[second].repeat_ok = true;
                }
                _ => {
                    let (gone, kept) = if choice == "drop_first" { (first, second) } else { (second, first) };
                    p.lines[kept].repeat_ok = true;
                    let removed = p.lines.remove(gone);
                    // Nenhuma fala restante mudou, mas o vídeo exportado ainda
                    // tem a fala tirada: o projeto fica marcado até redublar.
                    p.meta.pending_changes = true;
                    // Só o personagem da fala tirada sai, e só se ficou sem
                    // nenhuma: um personagem criado à mão e ainda vazio fica.
                    if let Some(old) = removed.character_id {
                        if p.lines_of(&old).count() == 0 {
                            p.characters.retain(|c| c.character_id != old);
                        }
                    }
                }
            }
        }
        _ => bail!("tipo de pergunta desconhecido: {kind}"),
    }
    Ok(changed)
}

/// As vozes instaladas com o gênero de cada uma, as de reserva por último.
pub fn installed_voices_by_gender() -> Vec<(String, Gender)> {
    let mut v: Vec<(String, Gender)> =
        crate::job::installed_voices().into_iter().map(|n| (n.clone(), crate::voices::gender_of(&n))).collect();
    v.sort_by_key(|(n, _)| crate::voices::is_reserve(n, "", ""));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Project, ProjectMeta};
    use dub_core::{Segment, Speaker};

    fn seg(i: usize, start: f64, end: f64, text: &str, speaker: &str, status: SpeakerStatus) -> Segment {
        let mut s = Segment::new(i, start, end, text);
        s.target_text = Some(format!("pt: {text}"));
        s.speaker = Some(Speaker(speaker.into()));
        s.speaker_status = Some(status);
        s.gender = Some(Gender::Male);
        s
    }

    fn project(segments: &[Segment]) -> Project {
        let meta: ProjectMeta = serde_json::from_value(serde_json::json!({
            "format": 1, "dub_version": "t", "title": "t",
            "request": crate::job::JobRequest::default(),
            "video": "v.mp4", "audio": "a.wav", "audio_hq": null, "voice_path": "voice.wav",
            "background_path": null, "separated": true, "ducked": false, "output": null,
            "transcript_source": "whisper", "unrecognized": []
        }))
        .unwrap();
        Project::from_run(std::path::Path::new("/tmp/x"), meta, segments, |s| {
            Some(if s.speaker.as_ref().unwrap().0 == "a" { "pm_alex" } else { "pm_santa" }.to_string())
        })
    }

    use SpeakerStatus::{Confirmed, Unknown};

    #[test]
    fn fala_em_duvida_vira_pergunta_e_a_resposta_muda_so_ela() {
        let mut p = project(&[
            seg(0, 0.0, 3.0, "one.", "a", Confirmed),
            seg(1, 4.0, 6.0, "two.", "b", Confirmed),
            seg(2, 60.0, 61.0, "three.", "a", Unknown),
        ]);
        // "Sem certeza" (parecida, mas não o bastante) não vira pergunta.
        p.lines[1].segment.speaker_status = Some(SpeakerStatus::Uncertain);
        let d = doubts(&p);
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].id.as_str(), d[0].kind, d[0].guess.as_str()), ("speaker:SEG_0003", DoubtKind::Speaker, "char:CHAR_001"));
        let ids: Vec<&str> = d[0].choices.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["char:CHAR_001", "char:CHAR_002", "new"]);
        // O personagem aparece com a voz e uma fala dele, e a pergunta traz a
        // fala anterior como contexto.
        assert_eq!(d[0].choices[0].label, "Fala de Personagem 1 (voz masculina · \"pt: one.\")");
        assert_eq!(d[0].context.as_deref(), Some("Logo antes (0:04 · Personagem 2): \"pt: two.\""));
        // Dá para ouvir a fala e uma amostra de cada personagem.
        assert_eq!(d[0].clips.len(), 3);
        assert_eq!((d[0].clips[1].start, d[0].clips[2].start), (0.0, 4.0));

        // Confirmar o palpite não muda o áudio e a pergunta some.
        let mut same = p.clone_for_test();
        assert!(!answer(&mut same, "speaker:SEG_0003", "char:CHAR_001", &[]).unwrap());
        assert!(doubts(&same).is_empty() && !same.lines[2].pending_audio);

        // "É outra pessoa": personagem novo com o gênero da fala, só ela refeita.
        assert!(answer(&mut p, "speaker:SEG_0003", "new", &[]).unwrap());
        assert_eq!(p.characters.len(), 3);
        assert_eq!(p.lines[2].character_id.as_deref(), Some("CHAR_003"));
        assert_eq!(p.characters[2].gender, Some(Gender::Male));
        assert_eq!(p.lines.iter().map(|l| l.pending_audio).collect::<Vec<_>>(), [false, false, true]);
        assert!(doubts(&p).is_empty());
        assert!(answer(&mut p, "speaker:SEG_0003", "new", &[]).is_err(), "já respondida");
    }

    #[test]
    fn personagem_de_uma_fala_so_pode_voltar_para_outro_e_sai_do_elenco() {
        let mut p = project(&[seg(0, 0.0, 3.0, "one", "a", Confirmed), seg(1, 60.0, 61.0, "two", "novo", Unknown)]);
        let d = doubts(&p);
        let ids: Vec<&str> = d[0].choices.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["char:CHAR_001", "char:CHAR_002"], "sem 'personagem novo': ela já é um");
        assert!(d[0].choices[1].label.contains("voz separada"));
        assert!(answer(&mut p, &d[0].id, "char:CHAR_001", &[]).unwrap());
        assert_eq!(p.characters.len(), 1);
        assert_eq!(p.lines[1].character_id.as_deref(), Some("CHAR_001"));
    }

    #[test]
    fn frase_partida_em_duas_falas_e_uma_pergunta_so() {
        let mut p = project(&[
            seg(0, 0.0, 3.0, "one.", "a", Confirmed),
            seg(1, 4.0, 6.0, "two.", "b", Confirmed),
            seg(2, 30.0, 33.0, "Robot's memory, synced and locked. This", "a", Unknown),
            seg(3, 41.0, 42.0, "is pretty freaky.", "a", Unknown),
            seg(4, 60.0, 61.0, "Another one.", "a", Unknown),
        ]);
        let d = doubts(&p);
        assert_eq!(d.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["speaker:SEG_0003", "speaker:SEG_0005"]);
        // Com mais de 12 s entre as duas, não é a mesma frase: são duas perguntas.
        let mut far = p.clone_for_test();
        far.lines[3].segment.start = 50.0;
        far.lines[3].segment.end = 51.0;
        assert_eq!(doubts(&far).len(), 3);
        assert_eq!((d[0].clips[0].start, d[0].clips[0].end), (30.0, 42.0));
        assert!(d[0].clips[0].text.contains("pretty freaky"));
        assert!(answer(&mut p, "speaker:SEG_0003", "char:CHAR_002", &[]).unwrap());
        assert_eq!(p.lines[2].character_id, p.lines[3].character_id);
        assert_eq!(p.lines[3].character_id.as_deref(), Some("CHAR_002"));
        assert_eq!(p.lines[4].character_id.as_deref(), Some("CHAR_001"), "a outra pergunta continua aberta");
        assert_eq!(doubts(&p).len(), 1);
    }

    #[test]
    fn genero_no_meio_da_escala_vira_pergunta_e_troca_a_voz() {
        let mut segs = vec![seg(0, 0.0, 3.0, "one", "a", Confirmed), seg(1, 4.0, 6.0, "two", "b", Confirmed)];
        segs[0].voice_gender = Some(-0.3);
        segs[1].voice_gender = Some(-0.02);
        let mut p = project(&segs);
        let d = doubts(&p);
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].id.as_str(), d[0].guess.as_str()), ("gender:CHAR_002", "male"));
        let voices = [("pf_dora".to_string(), Gender::Female), ("pm_alex".to_string(), Gender::Male)];
        assert!(answer(&mut p, "gender:CHAR_002", "female", &voices).unwrap());
        assert_eq!((p.characters[1].gender, p.characters[1].voice_id.as_deref()), (Some(Gender::Female), Some("pf_dora")));
        assert_eq!(p.lines[1].segment.gender, Some(Gender::Female));
        assert!(p.lines[1].pending_audio && !p.lines[0].pending_audio);
        assert!(doubts(&p).is_empty());
    }

    #[test]
    fn trocar_o_genero_refaz_a_concordancia_da_traducao() {
        let mut segs = vec![seg(0, 0.0, 3.0, "one", "a", Confirmed), seg(1, 4.0, 6.0, "Thank you, I'm tired.", "b", Confirmed)];
        segs[0].voice_gender = Some(-0.3);
        segs[1].voice_gender = Some(-0.02);
        segs[1].target_text = Some("Obrigado, estou cansado.".into());
        let mut p = project(&segs);
        p.meta.request.target_lang = "pt-BR".into();
        assert!(answer(&mut p, "gender:CHAR_002", "female", &[]).unwrap());
        assert_eq!(p.lines[1].segment.target_text.as_deref(), Some("Obrigada, estou cansada."));
        assert_eq!(p.lines[0].segment.target_text.as_deref(), Some("pt: one"), "só as falas do personagem mudam");
    }

    #[test]
    fn fala_repetida_vira_pergunta_e_pode_sair() {
        let lines = [
            seg(0, 0.0, 3.0, "Oh, God!", "a", Confirmed),
            seg(1, 3.2, 3.8, "We're done.", "b", Confirmed),
            seg(2, 4.0, 4.8, "we're done", "b", Confirmed),
            seg(3, 30.0, 31.0, "We're done.", "b", Confirmed),
        ];
        let mut p = project(&lines);
        let d = doubts(&p);
        assert_eq!(d.len(), 1, "a terceira está longe: não é repetição colada");
        assert_eq!((d[0].id.as_str(), d[0].guess.as_str()), ("repeat:SEG_0003", "keep"));
        let mut kept = p.clone_for_test();
        assert!(!answer(&mut kept, "repeat:SEG_0003", "keep", &[]).unwrap());
        assert!(doubts(&kept).is_empty() && kept.lines.len() == 4);
        // Um personagem criado à mão e ainda sem falas não some junto.
        p.add_character("Claptrap", None, &[]).unwrap();
        assert!(!p.meta.pending_changes);
        assert!(answer(&mut p, "repeat:SEG_0003", "drop_first", &[]).unwrap());
        assert_eq!(p.lines.iter().map(|l| l.segment_id.as_str()).collect::<Vec<_>>(), ["SEG_0001", "SEG_0003", "SEG_0004"]);
        assert!(doubts(&p).is_empty());
        assert!(p.meta.pending_changes, "o vídeo exportado ainda tem a fala tirada");
        assert!(p.characters.iter().any(|c| c.name == "Claptrap"));
        // O número das outras falas não muda: a 4 continua sendo a 4.
        assert_eq!(p.find_line("4").unwrap(), 2);
    }
}
