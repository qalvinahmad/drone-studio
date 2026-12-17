/** Analisis musik di perangkat: bentuk gelombang, tempo, dan ketukan pertama. */
export interface Track { duration: number; peaks: Float32Array }

const cache = new Map<string, Promise<AudioBuffer>>();

function decode(file: string) {
  let p = cache.get(file);
  if (!p) {
    p = (async () => {
      const r = await fetch(`/api/music/${file}`);
      if (!r.ok) throw new Error('Berkas musik tidak ditemukan. Pilih ulang musiknya.');
      return new OfflineAudioContext(1, 1, 22050).decodeAudioData(await r.arrayBuffer());
    })();
    p.catch(() => cache.delete(file));
    cache.set(file, p);
  }
  return p;
}

export async function track(file: string): Promise<Track> {
  const b = await decode(file);
  const x = b.getChannelData(0);
  const peaks = new Float32Array(1600);
  const step = x.length / peaks.length;
  for (let i = 0; i < peaks.length; i++) {
    let m = 0;
    for (let k = Math.floor(i * step); k < (i + 1) * step; k += 4) m = Math.max(m, Math.abs(x[k] ?? 0));
    peaks[i] = m;
  }
  const top = peaks.reduce((a, v) => Math.max(a, v), 1e-6);
  return { duration: b.duration, peaks: peaks.map((v) => v / top) };
}

/** Tempo dari autokorelasi lonjakan energi. Hasilnya perkiraan; bisa disunting. */
export async function detectBeat(file: string): Promise<{ bpm: number; offset: number }> {
  const b = await decode(file);
  const x = b.getChannelData(0);
  const hop = Math.round(b.sampleRate / 100);
  const n = Math.min(Math.floor(x.length / hop), 100 * 180);
  const on = new Float32Array(n);
  let prev = 0;
  let low = 0;
  for (let i = 0; i < n; i++) {
    let e = 0;
    for (let k = i * hop; k < (i + 1) * hop; k++) {
      low += 0.04 * (x[k] - low);
      e += low * low * 4 + x[k] * x[k] * 0.25;
    }
    const v = Math.log1p(e * 50);
    on[i] = Math.max(0, v - prev);
    prev = v;
  }
  const mean = on.reduce((a, v) => a + v, 0) / n;
  for (let i = 0; i < n; i++) on[i] -= mean;
  const corr = (lag: number) => {
    const a = Math.floor(lag);
    const f = lag - a;
    let s = 0;
    for (let i = 0; i + a + 1 < n; i++) s += on[i] * (on[i + a] * (1 - f) + on[i + a + 1] * f);
    return s / (n - a);
  };
  let best = { s: -Infinity, bpm: 120 };
  for (let bpm = 70; bpm <= 180; bpm += 0.25) {
    const lag = 6000 / bpm;
    // Kelipatan empat ketukan mempertajam tempo; bobot ringan ke sekitar 120.
    const w = Math.exp(-0.5 * (Math.log2(bpm / 120) / 0.9) ** 2);
    const s = (corr(lag) + corr(lag * 2) * 0.5 + corr(lag * 4) * 0.7) * w;
    if (s > best.s) best = { s, bpm };
  }
  const period = 6000 / best.bpm;
  let phase = { s: -Infinity, at: 0 };
  for (let p = 0; p < period; p++) {
    let s = 0;
    for (let i = p; i < n; i += period) s += on[Math.round(i)] ?? 0;
    if (s > phase.s) phase = { s, at: p };
  }
  return { bpm: Math.round(best.bpm * 4) / 4, offset: Math.round(phase.at) / 100 };
}
