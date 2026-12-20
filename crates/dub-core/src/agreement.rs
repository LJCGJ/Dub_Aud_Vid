//! Concordância de gênero da primeira pessoa em português.
//!
//! O tradutor não sabe quem fala: põe "obrigada" ou "estou assustada" na boca
//! de um homem. Aqui só se corrige o que é seguro: quem fala se referindo a
//! si mesmo ("obrigado/a", "estou cansado/a"). A quem a fala se dirige ("você
//! está assustada?") o Dub não sabe, e isso fica como o tradutor deixou.
use crate::Gender;

/// Verbos de ligação na primeira pessoa: o que vem depois descreve quem fala.
const FIRST_PERSON: [&str; 12] =
    ["estou", "tô", "to", "sou", "estava", "fiquei", "fico", "ando", "andei", "sinto-me", "sinto", "era"];
/// Palavras que podem ficar entre o verbo e o adjetivo.
const BETWEEN: [&str; 13] = ["não", "nao", "muito", "tão", "tao", "bem", "meio", "mais", "realmente", "só", "so", "ainda", "já"];
/// Terminações em que trocar a vogal final troca o gênero sem risco.
const ENDINGS: [(&str, &str); 3] = [("ado", "ada"), ("ido", "ida"), ("oso", "osa")];
/// Adjetivos comuns fora dessas terminações (forma masculina, feminina).
const ADJECTIVES: [(&str, &str); 22] = [
    ("sozinho", "sozinha"),
    ("pronto", "pronta"),
    ("certo", "certa"),
    ("errado", "errada"),
    ("louco", "louca"),
    ("maluco", "maluca"),
    ("velho", "velha"),
    ("novo", "nova"),
    ("preso", "presa"),
    ("morto", "morta"),
    ("vivo", "viva"),
    ("seguro", "segura"),
    ("tranquilo", "tranquila"),
    ("calmo", "calma"),
    ("sério", "séria"),
    ("farto", "farta"),
    ("cheio", "cheia"),
    ("limpo", "limpa"),
    ("sujo", "suja"),
    ("bêbado", "bêbada"),
    ("lindo", "linda"),
    ("bonito", "bonita"),
];

fn split(word: &str) -> (&str, &str, &str) {
    let start = word.find(|c: char| c.is_alphabetic()).unwrap_or(word.len());
    let end =
        word.rfind(|c: char| c.is_alphabetic()).map(|i| i + word[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(start);
    (&word[..start], &word[start..end], &word[end..])
}

fn keep_case(model: &str, new: &str) -> String {
    if model.chars().next().is_some_and(char::is_uppercase) {
        let mut c = new.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    } else {
        new.to_string()
    }
}

/// A forma do adjetivo no gênero pedido, se for uma palavra que este módulo
/// sabe flexionar; `None` deixa a palavra como está.
fn inflect(core: &str, gender: Gender) -> Option<String> {
    let lower = core.to_lowercase();
    let plural = lower.ends_with('s');
    let stem = lower.strip_suffix('s').unwrap_or(&lower);
    let pick = |m: &str, f: &str| if gender == Gender::Male { m.to_string() } else { f.to_string() };
    let target = ADJECTIVES.iter().find(|(m, f)| stem == *m || stem == *f).map(|(m, f)| pick(m, f)).or_else(|| {
        ENDINGS.iter().find(|(m, f)| stem.ends_with(m) || stem.ends_with(f)).map(|(m, f)| {
            let base = &stem[..stem.len() - 3];
            format!("{base}{}", pick(m, f))
        })
    })?;
    let target = if plural { format!("{target}s") } else { target };
    (target != lower).then(|| keep_case(core, &target))
}

/// Ajusta ao gênero de quem fala o que a frase diz de si mesma. Só para
/// português; outras línguas e falas sem gênero conhecido voltam iguais.
pub fn first_person(text: &str, gender: Option<Gender>, lang: &str) -> String {
    let Some(gender) = gender else { return text.to_string() };
    if !lang.to_lowercase().starts_with("pt") {
        return text.to_string();
    }
    let mut words: Vec<String> = text.split(' ').map(str::to_string).collect();
    // Depois de um verbo de ligação na primeira pessoa, quantas palavras ainda
    // podem ser o adjetivo; zera em qualquer pontuação.
    let mut window = 0usize;
    // "um pouco cansado": o "um" só mantém a janela se vier "pouco" depois
    // ("sou um advogado" não é adjetivo de quem fala).
    let mut after_um = 0usize;
    for w in words.iter_mut() {
        let (pre, core, post) = split(w);
        let lower = core.to_lowercase();
        let ends_clause = post.contains(|c: char| ",.;:!?…".contains(c));
        let mut next_window = 0;
        let mut replacement: Option<String> = None;
        if lower == "obrigado" || lower == "obrigada" {
            // Agradecimento: sempre no gênero de quem fala.
            replacement = inflect(core, gender).map(|new| format!("{pre}{new}{post}"));
        } else if FIRST_PERSON.contains(&lower.as_str()) {
            next_window = 3;
        } else if window > 0 {
            if BETWEEN.contains(&lower.as_str()) {
                next_window = window; // advérbio: não gasta a janela
            } else if lower != "um" {
                replacement = inflect(core, gender).map(|new| format!("{pre}{new}{post}"));
            }
        }
        if after_um > 0 && lower == "pouco" {
            next_window = after_um;
        }
        after_um = if lower == "um" { window } else { 0 };
        window = if ends_clause { 0 } else { next_window };
        if let Some(new) = replacement {
            *w = new;
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use Gender::{Female, Male};

    fn m(t: &str) -> String {
        first_person(t, Some(Male), "pt-BR")
    }
    fn f(t: &str) -> String {
        first_person(t, Some(Female), "pt-BR")
    }

    #[test]
    fn quem_fala_de_si_concorda_com_o_proprio_genero() {
        assert_eq!(m("Não estou assustada, mas está tudo bem."), "Não estou assustado, mas está tudo bem.");
        assert_eq!(m("Estou assustada."), "Estou assustado.");
        assert_eq!(f("Estou muito cansado hoje."), "Estou muito cansada hoje.");
        assert_eq!(f("Eu estava um pouco nervoso."), "Eu estava um pouco nervosa.");
        assert_eq!(m("Fiquei sozinha em casa."), "Fiquei sozinho em casa.");
        assert_eq!(f("Obrigado."), "Obrigada.");
        assert_eq!(m("Muito obrigada, senhor!"), "Muito obrigado, senhor!");
        assert_eq!(f("Sou advogado."), "Sou advogada.");
    }

    #[test]
    fn o_resto_da_frase_fica_como_o_tradutor_deixou() {
        // A quem a fala se dirige o Dub não sabe.
        assert_eq!(
            m("Por que não admite que está assustada com minha mão robô?"),
            "Por que não admite que está assustada com minha mão robô?"
        );
        // Substantivos e complementos depois do verbo não são adjetivo de quem fala.
        assert_eq!(m("Estou na estrada desde cedo."), "Estou na estrada desde cedo.");
        assert_eq!(m("Sou a pessoa errada para isso."), "Sou a pessoa errada para isso.");
        assert_eq!(f("Sou um soldado, não um herói."), "Sou um soldado, não um herói.");
        assert_eq!(f("Estou. Cansado é ele."), "Estou. Cansado é ele.");
        assert_eq!(m("Estou tendo pesadelos com essa partida."), "Estou tendo pesadelos com essa partida.");
        // Já concorda: não muda nada.
        assert_eq!(m("Estou cansado."), "Estou cansado.");
        // Sem gênero conhecido ou em outra língua: igual.
        assert_eq!(first_person("Estou assustada.", None, "pt-BR"), "Estou assustada.");
        assert_eq!(first_person("Estou assustada.", Some(Male), "es"), "Estou assustada.");
    }
}
