//! Leitura da legenda que o próprio vídeo mostra na tela, sem Python.
//!
//! Gameplay costuma trazer a legenda do jogo queimada na imagem: o texto
//! exato de cada fala, com pontuação e, muitas vezes, o nome de quem fala.
//! É uma fonte melhor que a transcrição para o que foi dito; a transcrição
//! continua valendo para o horário e para vídeos sem legenda.
//!
//! Duas etapas, as duas baratas:
//!
//! 1. [`find_lines`] acha as linhas de texto na faixa de baixo do quadro só
//!    com contas de imagem (pixels claros em traços finos). Não usa rede.
//! 2. [`TextReader`] lê cada linha com o reconhecedor do PP-OCRv3 (ONNX,
//!    10 MB), no mesmo ONNX Runtime das vozes.
//!
//! Medido nos 3 primeiros minutos de um gameplay de GTA 6 (450 quadros a
//! 2,5 por segundo, 2 núcleos): o detector de texto da mesma família levou
//! 928 s; achar as linhas por imagem e ler só os quadros que mudaram levou
//! 39 s no protótipo, com o mesmo texto nas falas longas.

use crate::piper::{ort_err, OrtEngine};
use dub_core::paths::{self, ModelKind};
use dub_core::{Device, DubError, Result};
use ort::value::Tensor;
use std::path::{Path, PathBuf};
use tracing::info;

pub const DEFAULT_MODEL: &str = "ch_PP-OCRv3_rec_infer";
/// Altura em que a faixa da legenda deve chegar aqui. Os limites de
/// [`find_lines`] foram medidos nessa altura.
pub const BAND_HEIGHT: usize = 224;
/// Altura de entrada do reconhecedor.
const REC_HEIGHT: usize = 48;
/// Largura máxima da linha já na altura do reconhecedor.
const REC_MAX_WIDTH: usize = 1600;
/// Claridade mínima (maior canal, 0–255) para um pixel ser tinta de legenda.
/// A linha cinza de uma segunda fala fica perto de 160; o cenário escuro
/// atrás da legenda, abaixo de 100.
const INK: u8 = 140;
/// Sequência horizontal de pixels claros maior que isto é cenário, não letra.
const MAX_STROKE: usize = 22;
/// Uma linha de texto tem pelo menos esta altura.
const MIN_LINE_HEIGHT: usize = 14;
/// E no máximo esta: acima disso é um bloco claro do cenário.
const MAX_LINE_HEIGHT: usize = 70;
/// Colunas com tinta para uma fileira contar como texto.
const MIN_ROW_INK: usize = 6;
/// Vão horizontal que ainda é a mesma linha (o espaço entre palavras tem ~12).
const MAX_GAP: usize = 60;

/// Um quadro (ou recorte) em RGB, 3 bytes por pixel, linha a linha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Rgb {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Result<Self> {
        if data.len() != width * height * 3 {
            return Err(DubError::Media(format!(
                "quadro com {} bytes, esperado {} ({}x{} RGB)",
                data.len(),
                width * height * 3,
                width,
                height
            )));
        }
        Ok(Self { width, height, data })
    }

    fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width + x) * 3;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    pub fn crop(&self, r: Rect) -> Rgb {
        let mut data = Vec::with_capacity(r.w * r.h * 3);
        for y in r.y..r.y + r.h {
            let a = (y * self.width + r.x) * 3;
            data.extend_from_slice(&self.data[a..a + r.w * 3]);
        }
        Rgb { width: r.w, height: r.h, data }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Onde há tinta de legenda: pixel claro que faz parte de um traço fino.
/// Áreas claras largas (céu, parede, faróis) ficam de fora.
pub fn ink_mask(band: &Rgb) -> Vec<bool> {
    let (w, h) = (band.width, band.height);
    let mut mask = vec![false; w * h];
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let p = band.px(x, y);
            if p[0].max(p[1]).max(p[2]) < INK {
                x += 1;
                continue;
            }
            let start = x;
            while x < w {
                let p = band.px(x, y);
                if p[0].max(p[1]).max(p[2]) < INK {
                    break;
                }
                x += 1;
            }
            if x - start <= MAX_STROKE {
                for m in &mut mask[y * w + start..y * w + x] {
                    *m = true;
                }
            }
        }
    }
    mask
}

/// Linhas de texto da faixa, de cima para baixo, com uma margem em volta.
pub fn find_lines(band: &Rgb) -> Vec<Rect> {
    lines_from_mask(&ink_mask(band), band.width, band.height)
}

fn lines_from_mask(mask: &[bool], w: usize, h: usize) -> Vec<Rect> {
    let row_ink: Vec<usize> = (0..h).map(|y| mask[y * w..(y + 1) * w].iter().filter(|m| **m).count()).collect();
    let mut out = Vec::new();
    let mut y = 0;
    while y < h {
        if row_ink[y] < MIN_ROW_INK {
            y += 1;
            continue;
        }
        let top = y;
        while y < h && row_ink[y] >= MIN_ROW_INK {
            y += 1;
        }
        let height = y - top;
        if !(MIN_LINE_HEIGHT..=MAX_LINE_HEIGHT).contains(&height) {
            continue;
        }
        // Colunas com tinta nessa faixa de fileiras; fica o maior grupo.
        let cols: Vec<usize> = (0..w).filter(|&x| (top..y).any(|yy| mask[yy * w + x])).collect();
        let mut best: Option<(usize, usize, usize)> = None; // (colunas, início, fim)
        let mut i = 0;
        while i < cols.len() {
            let mut j = i;
            while j + 1 < cols.len() && cols[j + 1] - cols[j] <= MAX_GAP {
                j += 1;
            }
            let n = j - i + 1;
            if best.is_none_or(|b| n > b.0) {
                best = Some((n, cols[i], cols[j]));
            }
            i = j + 1;
        }
        let Some((n, x0, x1)) = best else { continue };
        // Texto de verdade enche a caixa: descarta risco solto e brilho.
        if x1 - x0 < 24 || n * 3 < (x1 - x0) {
            continue;
        }
        let (px, py) = (10, 6);
        let rx = x0.saturating_sub(px);
        let ry = top.saturating_sub(py);
        out.push(Rect { x: rx, y: ry, w: (x1 + px + 1).min(w) - rx, h: (y + py).min(h) - ry });
    }
    out
}

/// Resumo pequeno da tinta do quadro, para saber se a legenda mudou sem ler
/// de novo. Dois quadros com a mesma legenda dão resumos quase iguais.
pub fn ink_signature(band: &Rgb) -> Vec<u16> {
    const COLS: usize = 96;
    const ROWS: usize = 12;
    let mask = ink_mask(band);
    let mut sig = vec![0u16; COLS * ROWS];
    for y in 0..band.height {
        let r = y * ROWS / band.height.max(1);
        for x in 0..band.width {
            if mask[y * band.width + x] {
                let c = x * COLS / band.width.max(1);
                sig[r * COLS + c] = sig[r * COLS + c].saturating_add(1);
            }
        }
    }
    sig
}

/// `true` quando os dois resumos são da mesma legenda.
pub fn same_ink(a: &[u16], b: &[u16]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff: u32 = a.iter().zip(b).map(|(x, y)| u32::from(x.abs_diff(*y))).sum();
    let total: u32 = a.iter().chain(b).map(|v| u32::from(*v)).sum();
    diff * 100 <= total.max(1) * 12
}

/// O que foi lido numa linha e a confiança média das letras (0 a 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub text: String,
    pub confidence: f32,
}

pub struct TextReader {
    engine: OrtEngine,
    /// Índice da rede → caractere. O 0 é o "vazio" do CTC.
    chars: Vec<String>,
}

impl TextReader {
    pub fn load(model: &str, threads: usize) -> Result<Self> {
        let path = resolve_model(model)?;
        info!(model = %path.display(), "carregando leitor de legenda da tela");
        // Linhas pequenas, uma de cada vez: a CPU dá conta e não disputa a
        // GPU com a transcrição nem com as vozes.
        let engine = OrtEngine::open("leitor de legenda", &path, Device::Cpu, threads)?;
        let dict: String = engine.run(|session| {
            let meta = session.metadata().map_err(ort_err)?;
            meta.custom("character").ok_or_else(|| DubError::EngineUnavailable {
                engine: "leitor de legenda".into(),
                reason: "o modelo não traz a lista de caracteres (metadado 'character')".into(),
            })
        })?;
        let mut chars = vec![String::new()];
        chars.extend(dict.split('\n').map(str::to_string));
        chars.push(" ".into());
        Ok(Self { engine, chars })
    }

    pub fn model_available(model: &str) -> bool {
        resolve_model(model).is_ok()
    }

    /// Lê uma linha de texto já recortada.
    pub fn read_line(&self, line: &Rgb) -> Result<Reading> {
        if line.width < 8 || line.height < 8 {
            return Ok(Reading { text: String::new(), confidence: 0.0 });
        }
        let w = ((line.width * REC_HEIGHT) as f32 / line.height as f32).round() as usize;
        let w = w.clamp(16, REC_MAX_WIDTH);
        let input = to_tensor(line, w, REC_HEIGHT);
        let chars = &self.chars;
        self.engine.run(|session| {
            let x = Tensor::from_array(([1usize, 3, REC_HEIGHT, w], input.clone())).map_err(ort_err)?;
            let outputs = session.run(ort::inputs!["x" => x]).map_err(ort_err)?;
            let (shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(ort_err)?;
            let classes = *shape.last().unwrap_or(&0) as usize;
            if classes == 0 {
                return Ok(Reading { text: String::new(), confidence: 0.0 });
            }
            Ok(ctc_decode(data, classes, chars))
        })
    }

    /// Acha as linhas da faixa e lê cada uma, de cima para baixo.
    pub fn read_band(&self, band: &Rgb) -> Result<Vec<(Rect, Reading)>> {
        let mut out = Vec::new();
        for r in find_lines(band) {
            let reading = self.read_line(&band.crop(r))?;
            if !reading.text.is_empty() {
                out.push((r, reading));
            }
        }
        Ok(out)
    }
}

/// Redimensiona (bilinear) para `w`x`h` e entrega no formato da rede:
/// canais B, G, R separados, cada valor em -1..1.
fn to_tensor(img: &Rgb, w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; 3 * w * h];
    let sx = img.width as f32 / w as f32;
    let sy = img.height as f32 / h as f32;
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (img.height - 1) as f32);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(img.height - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (img.width - 1) as f32);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(img.width - 1);
            let (a, b, c, d) = (img.px(x0, y0), img.px(x1, y0), img.px(x0, y1), img.px(x1, y1));
            for ch in 0..3 {
                let top = f32::from(a[ch]) * (1.0 - tx) + f32::from(b[ch]) * tx;
                let bottom = f32::from(c[ch]) * (1.0 - tx) + f32::from(d[ch]) * tx;
                let v = top * (1.0 - ty) + bottom * ty;
                // A rede foi treinada com imagens em BGR.
                out[(2 - ch) * w * h + y * w + x] = v / 127.5 - 1.0;
            }
        }
    }
    out
}

/// Decodificação CTC gulosa: a classe mais provável de cada passo, sem
/// repetir a anterior e sem o vazio.
fn ctc_decode(data: &[f32], classes: usize, chars: &[String]) -> Reading {
    let mut text = String::new();
    let (mut sum, mut n) = (0.0f32, 0u32);
    let mut prev = 0usize;
    for step in data.chunks_exact(classes) {
        let (best, p) = step.iter().enumerate().fold((0usize, f32::MIN), |acc, (i, v)| if *v > acc.1 { (i, *v) } else { acc });
        if best != 0 && best != prev {
            if let Some(c) = chars.get(best) {
                text.push_str(c);
                sum += p;
                n += 1;
            }
        }
        prev = best;
    }
    let text = text.trim().to_string();
    let confidence = if n == 0 { 0.0 } else { sum / n as f32 };
    Reading { text, confidence }
}

fn resolve_model(model: &str) -> Result<PathBuf> {
    let p = Path::new(model);
    if p.extension().is_some() && p.is_file() {
        return Ok(p.to_path_buf());
    }
    paths::find(ModelKind::ScreenText, &format!("{model}.onnx")).ok_or_else(|| DubError::EngineUnavailable {
        engine: "leitor de legenda".into(),
        reason: format!(
            "modelo '{model}' não encontrado em {:?} (rode: dub models download {model})",
            paths::model_dirs(ModelKind::ScreenText)
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Faixa preta com retângulos claros nas posições pedidas.
    fn band(w: usize, h: usize, boxes: &[(usize, usize, usize, usize)]) -> Rgb {
        let mut data = vec![12u8; w * h * 3];
        for &(x, y, bw, bh) in boxes {
            for yy in y..y + bh {
                for xx in x..x + bw {
                    let i = (yy * w + xx) * 3;
                    data[i..i + 3].copy_from_slice(&[240, 240, 240]);
                }
            }
        }
        Rgb::new(w, h, data).unwrap()
    }

    /// "Letras": traços verticais de 4 px a cada 10, em duas linhas.
    fn fake_text(x0: usize, y: usize, letters: usize) -> Vec<(usize, usize, usize, usize)> {
        (0..letters).map(|i| (x0 + i * 10, y, 4, 24)).collect()
    }

    #[test]
    fn acha_duas_linhas_e_ignora_area_clara_larga() {
        let mut boxes = fake_text(300, 40, 30);
        boxes.extend(fake_text(360, 100, 12));
        boxes.push((900, 150, 400, 60)); // cenário claro
        let lines = find_lines(&band(1400, BAND_HEIGHT, &boxes));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].y < lines[1].y);
        assert!(lines[0].x <= 300 && lines[0].x + lines[0].w >= 300 + 29 * 10 + 4);
        assert!(lines[1].x <= 360 && lines[1].x + lines[1].w >= 360 + 11 * 10 + 4);
    }

    #[test]
    fn faixa_vazia_nao_tem_linha() {
        assert!(find_lines(&band(800, BAND_HEIGHT, &[])).is_empty());
        // Um risco fino sozinho não é texto.
        assert!(find_lines(&band(800, BAND_HEIGHT, &[(100, 50, 4, 3)])).is_empty());
    }

    #[test]
    fn o_resumo_da_tinta_distingue_legendas() {
        let a = ink_signature(&band(1400, BAND_HEIGHT, &fake_text(300, 40, 30)));
        let same = ink_signature(&band(1400, BAND_HEIGHT, &fake_text(300, 40, 30)));
        let other = ink_signature(&band(1400, BAND_HEIGHT, &fake_text(500, 40, 18)));
        let none = ink_signature(&band(1400, BAND_HEIGHT, &[]));
        assert!(same_ink(&a, &same));
        assert!(!same_ink(&a, &other));
        assert!(!same_ink(&a, &none));
        assert!(same_ink(&none, &none));
    }

    #[test]
    fn ctc_junta_repetidos_e_pula_o_vazio() {
        let chars: Vec<String> = ["", "O", "k", " "].iter().map(|s| s.to_string()).collect();
        // passos: O O vazio k k
        let steps = [1usize, 1, 0, 2, 2];
        let mut data = Vec::new();
        for s in steps {
            let mut row = vec![0.02f32; 4];
            row[s] = 0.94;
            data.extend(row);
        }
        let r = ctc_decode(&data, 4, &chars);
        assert_eq!(r.text, "Ok");
        assert!((r.confidence - 0.94).abs() < 1e-5);
    }

    #[test]
    fn quadro_com_tamanho_errado_e_recusado() {
        assert!(Rgb::new(10, 10, vec![0; 10]).is_err());
    }
}
