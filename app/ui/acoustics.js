"use strict";

// PCM mono em 48 kHz. Janelas de 85 ms a cada 40 ms.
function analyzeClip(samples) {
  const rate = 48000, n = 4096;
  const real = new Float64Array(n), imag = new Float64Array(n);
  const powers = new Float64Array(n / 2);
  const window = Float64Array.from(real, (_, i) => 0.5 - 0.5 * Math.cos(2 * Math.PI * i / n));
  const pitches = [], details = [], columns = [];
  const bins = new Float64Array(n / 2);
  const profile = new Float64Array(30);
  let energy = 0, peak = 0, active = 0;
  for (const x of samples) {
    energy += x * x;
    peak = Math.max(peak, Math.abs(x));
  }
  for (let start = 0; start + n <= samples.length; start += 1920) {
    const frame = samples.subarray(start, start + n);
    let mean = 0;
    for (const x of frame) mean += x / n;
    let sum = 0;
    for (let i = 0; i < n; i++) {
      const x = frame[i] - mean;
      real[i] = x * window[i];
      sum += x * x;
    }
    // 160 linhas de 50 Hz, da base até 8 kHz. Silêncio preserva o tempo.
    const column = new Uint8Array(160);
    columns.push(column);
    if (sum / n < 1e-7) continue;
    active++;
    const hz = fundamental(frame);

    imag.fill(0);
    fft(real, imag);
    let power = 0, support = 0;
    for (let k = 2; k * rate / n < 20000; k++) {
      const bin = real[k] ** 2 + imag[k] ** 2;
      powers[k] += bin;
      bins[k] = bin;
      const row = Math.floor(k * rate / n / 50);
      if (row < column.length) {
        // Escala fixa de -90 a 0 dBFS, corrigida pelo ganho da janela Hann.
        const db = 10 * Math.log10(bin / ((n / 4) ** 2));
        column[row] = Math.max(column[row], Math.min(255, Math.round((db + 90) * 255 / 90)));
      }
      power += bin;
      if (hz != null && Math.abs(k * rate / n - hz) <= 2 * rate / n) support += bin;
    }
    // Evita aceitar sub-harmônicos ou agudos rebatidos pela redução da taxa.
    if (hz != null && support > 0.005 * power) {
      pitches.push(hz);
      details.push(periodicDetails(frame, bins, hz, mean));
    }
  }
  const bands = [0, 0, 0];
  let weighted = 0, magnitude = 0;
  for (let k = 2; k < powers.length; k++) {
    const hz = k * rate / n;
    bands[hz < 250 ? 0 : hz < 4000 ? 1 : 2] += powers[k];
    if (hz < 20000) profile[Math.floor(3 * Math.log2(hz / 20))] += powers[k];
    weighted += hz * Math.sqrt(powers[k]);
    magnitude += Math.sqrt(powers[k]);
  }
  const total = bands.reduce((a, b) => a + b);
  const db = x => x > 0 ? 20 * Math.log10(x) : null;
  const valid = pitches.length >= 3 && pitches.length >= active * 0.15;
  function median(values) {
    const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
    if (!valid || sorted.length < Math.max(3, details.length * 0.3)) return null;
    const mid = Math.floor(sorted.length / 2);
    return (sorted[mid] + sorted[sorted.length - 1 - mid]) / 2;
  }
  return {
    columns, profile,
    hnr: median(details.map(d => d.hnr)),
    harmonics: [0, 1, 2, 3].map(i => median(details.map(d => d.relative[i]))),
    formants: [0, 1, 2].map(i => median(details.map(d => d.formants[i]))),
    seconds: samples.length / rate, rms: db(Math.sqrt(energy / samples.length)), peak: db(peak),
    low: valid ? Math.min(...pitches) : null, high: valid ? Math.max(...pitches) : null,
    f0: valid ? pitches.reduce((a, b) => a + b) / pitches.length : null,
    periodic: active ? 100 * pitches.length / active : null,
    centroid: magnitude ? weighted / magnitude : null,
    bands: bands.map(x => total ? 100 * x / total : null),
  };
}

// Diferença normalizada do YIN. Média de seis amostras para reduzir o custo.
// Primeiro mínimo local forte, com interpolação parabólica. Rejeita ruído.
function fundamental(frame) {
  const x = new Float64Array(512);
  for (let i = 0; i < x.length; i++) {
    for (let j = 0; j < 6; j++) x[i] += frame[i * 6 + j] / 6;
  }
  const d = new Float64Array(136);
  let sum = 0;
  for (let lag = 1; lag < d.length; lag++) {
    let diff = 0;
    for (let i = 0; i < 376; i++) diff += (x[i] - x[i + lag]) ** 2;
    sum += diff;
    d[lag] = sum ? diff * lag / sum : 1;
    const k = lag - 1;
    if (k >= 2 && d[k] < 0.15 && d[k] < d[k - 1] && d[k] <= d[lag]) {
      const offset = (d[k - 1] - d[lag]) / (2 * (d[k - 1] + d[lag] - 2 * d[k]));
      const hz = 8000 / (k + offset);
      return hz >= 60 && hz <= 600 ? hz : null;
    }
  }
  return null;
}

function fft(re, im) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i++) {
    let bit = n >> 1;
    while (j & bit) { j ^= bit; bit >>= 1; }
    j ^= bit;
    if (i < j) [re[i], re[j]] = [re[j], re[i]];
  }
  for (let size = 2; size <= n; size *= 2) {
    const cos = Math.cos(-2 * Math.PI / size), sin = Math.sin(-2 * Math.PI / size);
    for (let base = 0; base < n; base += size) {
      let a = 1, b = 0;
      for (let i = base; i < base + size / 2; i++) {
        const j = i + size / 2;
        const r = re[j] * a - im[j] * b, t = re[j] * b + im[j] * a;
        re[j] = re[i] - r;
        im[j] = im[i] - t;
        re[i] += r;
        im[i] += t;
        const next = a * cos - b * sin;
        b = a * sin + b * cos;
        a = next;
      }
    }
  }
}

if (typeof module !== "undefined") module.exports = analyzeClip;

// Energia em torno de cada múltiplo de F0. Usa a mesma largura para todas as parciais.
function periodicDetails(frame, bins, hz, mean) {
  const harmonics = [];
  for (let h = 1; h * hz < 5000; h++) {
    const center = Math.round(h * hz * frame.length / 48000);
    let power = 0;
    for (let i = center - 2; i <= center + 2; i++) power += bins[i];
    harmonics.push(power);
  }
  const relative = harmonics.slice(1, 5).map(p =>
    p > harmonics[0] * 1e-6 ? 10 * Math.log10(p / harmonics[0]) : null);

  // HNR aproximada pela correlação normalizada no período estimado.
  const period = 48000 / hz;
  const lag = Math.floor(period), frac = period - lag;
  let xy = 0, xx = 0, yy = 0;
  for (let i = lag + 1; i < frame.length; i++) {
    const x = frame[i] - mean;
    const y = frame[i - lag] * (1 - frac) + frame[i - lag - 1] * frac - mean;
    xy += x * y;
    xx += x * x;
    yy += y * y;
  }
  const r = xy / Math.sqrt(xx * yy);
  const hnr = r > 0 && r < 1 ? 10 * Math.log10(r / (1 - r)) : null;
  return { relative, hnr, formants: envelopePeaks(harmonics, hz) };
}

// Estimativa exploratória para vogais sustentadas. Procura três ressonâncias
// distintas na envoltória harmônica. Rejeita espectros esparsos e F0 alta.
function envelopePeaks(power, hz) {
  if (hz > 250) return [];
  const floor = Math.max(...power) * 1e-5;
  if (power.filter(p => p > floor).length < 9) return [];
  const db = power.map(p => 10 * Math.log10(Math.max(p, floor)));
  const smooth = db.map((v, i) => ((db[i - 1] ?? v) + 2 * v + (db[i + 1] ?? v)) / 4);
  const peaks = [];
  const span = Math.max(2, Math.round(350 / hz));
  for (let i = 1; i < smooth.length - 1; i++) {
    const y = smooth[i], left = smooth[i - 1], right = smooth[i + 1];
    if (y <= left || y < right) continue;
    const depth = y - Math.max(Math.min(...smooth.slice(Math.max(0, i - span), i)),
      Math.min(...smooth.slice(i + 1, i + span + 1)));
    if (depth < 3) continue;
    const f = hz * (i + 1 + (left - right) / (2 * (left + right - 2 * y)));
    if (f < 200 || f > 4000 || (peaks.length && f - peaks.at(-1) < 300)) continue;
    peaks.push(f);
  }
  return peaks.length >= 3 && peaks[0] <= 1100 && peaks[1] >= 650 && peaks[1] <= 3000 &&
    peaks[2] >= 1600 ? peaks.slice(0, 3) : [];
}

// Cosseno das amplitudes em bandas de 1/3 de oitava. Sem classificação de locutor.
function spectralMatch(a, b) {
  let dot = 0, aa = 0, bb = 0;
  for (let i = 0; i < a.length; i++) {
    dot += Math.sqrt(a[i] * b[i]);
    aa += a[i];
    bb += b[i];
  }
  return aa && bb ? Math.min(1, dot / Math.sqrt(aa * bb)) : null;
}
analyzeClip.spectralMatch = spectralMatch;
