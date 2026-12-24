//! Encaixe temporal: a tradução em português costuma ser 15–30% mais longa que
//! o inglês. Esta etapa decide **quanto acelerar** cada fala e **quanto pode
//! transbordar** para o silêncio seguinte sem atropelar a próxima fala.
//!
//! Estratégia (em ordem):
//! 1. Se a dublagem já cabe na janela, nada a fazer.
//! 2. Usa a folga até o início do próximo segmento (`gap`), até `max_overflow`.
//! 3. Se ainda não cabe, calcula o fator de velocidade, limitado a `max_speed`.
//! 4. Se mesmo no `max_speed` não cabe, aceita o transbordo (melhor atropelar
//!    um pouco do que ficar ininteligível).

use crate::segment::Segment;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingConfig {
    /// Velocidade máxima aceitável (1.35 ainda soa natural; acima disso fica "corrido").
    pub max_speed: f32,
    /// Velocidade mínima (para falas curtas em janelas longas, não desacelera além disso).
    pub min_speed: f32,
    /// Quanto do silêncio seguinte pode ser usado, em segundos.
    pub max_overflow: f64,
    /// Margem a deixar antes da próxima fala, em segundos.
    pub safety_gap: f64,
    /// Quanto a dublagem pode passar do fim da fala do ator sem acelerar,
    /// em segundos. Acima disso a boca parada com voz saindo se nota.
    pub lip_slack: f64,
}

impl Default for TimingConfig {
    fn default() -> Self {
        Self { max_speed: 1.35, min_speed: 0.9, max_overflow: 1.5, safety_gap: 0.15, lip_slack: 0.25 }
    }
}

/// Decisão de encaixe para um segmento.
#[derive(Debug, Clone, PartialEq)]
pub struct FitPlan {
    /// Fator a aplicar ao áudio sintetizado (>1 = mais rápido).
    pub speed: f32,
    /// Janela efetiva disponível (duração do segmento + folga usada).
    pub window: f64,
    /// Quanto vai transbordar além da janela mesmo após acelerar (0 se coube).
    pub overflow: f64,
}

/// Calcula o plano de encaixe para o segmento `i` dado a duração da dublagem.
///
/// `next_start` é o início do próximo segmento (None no último).
pub fn plan_fit(seg: &Segment, dubbed_len: f64, next_start: Option<f64>, cfg: &TimingConfig) -> FitPlan {
    let base = seg.duration();

    // Folga até a próxima fala, respeitando margem e limite.
    let gap = next_start.map(|ns| (ns - seg.end - cfg.safety_gap).max(0.0)).unwrap_or(cfg.max_overflow).min(cfg.max_overflow);

    let window = base + gap;

    if dubbed_len <= 0.0 || window <= 0.0 {
        return FitPlan { speed: 1.0, window, overflow: 0.0 };
    }

    // Cabe na janela base sem acelerar? Talvez até possa desacelerar um pouco.
    if dubbed_len <= base {
        let slow = (dubbed_len / base) as f32;
        let speed = slow.max(cfg.min_speed).min(1.0);
        return FitPlan { speed, window, overflow: 0.0 };
    }

    // Maior que a fala do ator: primeiro acelera para terminar junto com
    // ele (com uma pequena tolerância), até o limite em que ainda soa
    // natural. Usar o silêncio seguinte sem acelerar deixava a dublagem
    // falando quase um segundo com a boca do ator já fechada. O silêncio só
    // recebe o que sobrar depois de acelerar.
    let lip = base + cfg.lip_slack.min(gap);
    let speed = ((dubbed_len / lip) as f32).clamp(1.0, cfg.max_speed);
    let final_len = dubbed_len / speed as f64;
    let overflow = (final_len - window).max(0.0);

    FitPlan { speed, window, overflow }
}

/// Aplica `plan_fit` a toda a lista, preenchendo `speed_factor`.
/// Devolve os planos na mesma ordem.
pub fn plan_all(segments: &mut [Segment], dubbed_lens: &[f64], cfg: &TimingConfig) -> Vec<FitPlan> {
    let n = segments.len();
    let mut plans = Vec::with_capacity(n);
    for i in 0..n {
        let next_start = segments.get(i + 1).map(|s| s.start);
        let len = dubbed_lens.get(i).copied().unwrap_or(0.0);
        let mut plan = plan_fit(&segments[i], len, next_start, cfg);
        if let Some(t) = segments[i].tuning.filter(|t| t.valid() && t.speed != 1.0 && len > 0.0 && plan.window > 0.0) {
            // A preferência não pode aumentar o transbordo nem ultrapassar o limite do projeto.
            let needed = (len / plan.window) as f32;
            let floor = cfg.min_speed.max(needed).min(plan.speed);
            plan.speed = (plan.speed * t.speed).max(floor).min(cfg.max_speed.max(floor));
            plan.overflow = (len / plan.speed as f64 - plan.window).max(0.0);
        }
        segments[i].speed_factor = plan.speed;
        plans.push(plan);
    }
    plans
}

/// Pausa mínima entre o fim de uma fala dublada e o começo da seguinte.
const BREATH: f64 = 0.08;
/// Quanto uma fala pode começar antes do ator para dar lugar a si mesma.
const MAX_EARLY: f64 = 0.6;
/// Quanto uma fala pode atrasar para esperar a anterior terminar.
const MAX_LATE: f64 = 0.8;

/// Decide onde cada fala dublada começa de verdade, para uma não tocar em
/// cima da outra.
///
/// `starts` são os inícios das falas do ator, em ordem; `durations`, quanto
/// dura cada dublagem já na velocidade final (0 para trecho sem dublagem,
/// que é ignorado). Em português a fala costuma sair mais longa que a
/// janela do original, e num diálogo rápido a sobra invadia a fala
/// seguinte: duas vozes sintetizadas ao mesmo tempo. Aqui a fala que não
/// cabe primeiro recua para o silêncio que houver antes dela; se ainda
/// invadir, a seguinte espera. Os dois movimentos têm limite, para a voz
/// não se afastar da boca: acima dele sobra alguma sobreposição.
pub fn place(starts: &[f64], durations: &[f64]) -> Vec<f64> {
    let mut placed = starts.to_vec();
    let spoken: Vec<usize> = (0..starts.len()).filter(|&i| durations.get(i).copied().unwrap_or(0.0) > 0.0).collect();
    // 1. Recuar para o silêncio anterior o que invadiria a fala seguinte.
    for k in 0..spoken.len() {
        let i = spoken[k];
        let Some(&next) = spoken.get(k + 1) else { break };
        let need = placed[i] + durations[i] + BREATH - starts[next];
        if need <= 0.0 {
            continue;
        }
        let floor = if k == 0 { 0.0 } else { placed[spoken[k - 1]] + durations[spoken[k - 1]] + BREATH };
        let free = (placed[i] - floor).max(0.0);
        placed[i] -= need.min(free).min(MAX_EARLY);
    }
    // 2. O que ainda invade faz a seguinte esperar.
    for k in 1..spoken.len() {
        let (prev, i) = (spoken[k - 1], spoken[k]);
        let earliest = placed[prev] + durations[prev] + BREATH;
        if placed[i] < earliest {
            placed[i] = earliest.min(starts[i] + MAX_LATE);
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fala_que_nao_cabe_recua_para_o_silencio_de_antes() {
        // Janela de 0,3 s, dublagem de 1,2 s, 2 s de silêncio antes.
        let p = place(&[0.0, 3.0, 3.3], &[0.8, 1.2, 1.0]);
        assert_eq!(p[0], 0.0);
        assert!((p[1] - 2.4).abs() < 1e-9, "{p:?}"); // recuou o limite, 0,6 s
                                                     // O resto a seguinte espera: começa quando a anterior termina.
        assert!((p[2] - (2.4 + 1.2 + BREATH)).abs() < 1e-9, "{p:?}");
        assert!(p[1] + 1.2 <= p[2]);
    }

    #[test]
    fn quem_cabe_nao_sai_do_lugar() {
        let starts = [1.0, 3.0, 5.0];
        assert_eq!(place(&starts, &[1.5, 1.0, 2.0]), starts);
    }

    #[test]
    fn sem_silencio_antes_a_seguinte_espera_ate_o_limite() {
        // Três falas coladas, todas longas demais.
        let p = place(&[0.0, 1.0, 2.0], &[1.5, 1.5, 1.5]);
        assert_eq!(p[0], 0.0);
        assert!((p[1] - 1.58).abs() < 1e-9, "{p:?}");
        // A terceira precisaria atrasar 1,16 s; o limite é 0,8 s.
        assert!((p[2] - 2.8).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn trecho_sem_dublagem_nao_atrapalha() {
        // O do meio é canto (sem áudio): não entra na conta.
        let p = place(&[0.0, 0.5, 1.0], &[1.2, 0.0, 1.0]);
        assert_eq!(p[1], 0.5);
        assert!((p[2] - 1.28).abs() < 1e-9, "{p:?}");
    }

    fn seg(start: f64, end: f64) -> Segment {
        Segment::new(0, start, end, "x")
    }

    #[test]
    fn perfil_respeita_o_limite_e_nao_aumenta_transbordo() {
        use crate::pipeline::VoiceTuning;
        let mut segments = [seg(0.0, 1.0), seg(1.0, 2.0)];
        let mut profile = VoiceTuning { semitones: 0.0, tilt: 0.0, bass_db: 0.0, speed: 0.95 };
        segments[0].tuning = Some(profile);
        let cfg = TimingConfig::default();
        let plans = plan_all(&mut segments, &[1.2, 1.0], &cfg);
        assert_eq!(plans[0].speed, 1.2);
        assert_eq!(plans[1].speed, 1.0);
        profile.speed = 1.05;
        segments[0].tuning = Some(profile);
        assert_eq!(plan_all(&mut segments, &[1.34, 1.0], &cfg)[0].speed, cfg.max_speed);
        profile.bass_db = f32::NAN;
        assert!(!profile.valid());
    }

    #[test]
    fn fits_without_change() {
        let p = plan_fit(&seg(0.0, 2.0), 2.0, Some(5.0), &TimingConfig::default());
        assert_eq!(p.speed, 1.0);
        assert_eq!(p.overflow, 0.0);
    }

    #[test]
    fn acelera_para_terminar_com_o_ator_antes_de_usar_o_silencio() {
        // dub 2,5 s, ator fala 2 s, próxima fala só em 4 s. Antes a dublagem
        // ficava em 1,0 e falava 0,5 s com a boca do ator fechada.
        let p = plan_fit(&seg(0.0, 2.0), 2.5, Some(4.0), &TimingConfig::default());
        assert!((p.speed - 2.5 / 2.25).abs() < 1e-3, "{}", p.speed);
        assert_eq!(p.overflow, 0.0);
        // Passa só um pouquinho: não mexe.
        let p = plan_fit(&seg(0.0, 2.0), 2.2, Some(4.0), &TimingConfig::default());
        assert_eq!(p.speed, 1.0);
        // Muito maior: vai ao limite e o resto usa o silêncio, sem transbordar.
        let p = plan_fit(&seg(0.0, 1.2), 2.0, Some(3.0), &TimingConfig::default());
        assert_eq!(p.speed, 1.35);
        assert_eq!(p.overflow, 0.0);
    }

    #[test]
    fn speeds_up_when_needed() {
        // dub 3s, janela 2s, próxima fala logo em 2.2 → folga 0.05 → precisa acelerar
        let p = plan_fit(&seg(0.0, 2.0), 3.0, Some(2.2), &TimingConfig::default());
        assert!(p.speed > 1.3 && p.speed <= 1.35);
        assert!(p.overflow > 0.0); // mesmo no máximo, transborda um pouco
    }

    #[test]
    fn slows_short_speech_a_little() {
        let p = plan_fit(&seg(0.0, 2.0), 1.0, Some(5.0), &TimingConfig::default());
        assert_eq!(p.speed, 0.9); // limitado pelo min_speed
    }
}
