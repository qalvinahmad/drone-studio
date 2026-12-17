/**
 * Heads-up readouts over the 3D view: frame rate, the lights coming up in
 * the next seconds, and (for a live fleet) battery levels.
 */
import { useEffect, useState } from 'react';
import type { Evaluator } from '../engine';
import { useFps } from '../fps';
import type { LiveStatus, Segment } from '../types';

const AHEAD = 8;
const SAMPLE = 384;

interface Cue { at: number; colors: { rgb: [number, number, number]; share: number }[] }

/** The three most common colours (5 bits a channel) at each of the next seconds. */
function upcoming(ev: Evaluator, t: number): Cue[] {
  const out: Cue[] = [];
  const step = Math.max(1, Math.floor(ev.n / SAMPLE));
  for (let s = 0; s <= AHEAD; s++) {
    const at = t + s;
    if (at > ev.duration) break;
    const tally = new Map<number, { n: number; r: number; g: number; b: number }>();
    let lit = 0;
    for (let d = 0; d < ev.n; d += step) {
      const [r, g, b] = ev.color(at, d);
      if (r + g + b < 24) continue;
      lit++;
      const key = (r >> 3) << 10 | (g >> 3) << 5 | (b >> 3);
      const e = tally.get(key) ?? { n: 0, r: 0, g: 0, b: 0 };
      e.n++; e.r += r; e.g += g; e.b += b;
      tally.set(key, e);
    }
    const top = [...tally.values()].sort((a, b) => b.n - a.n).slice(0, 3);
    out.push({
      at: s,
      colors: top.map((e) => ({ rgb: [e.r / e.n, e.g / e.n, e.b / e.n].map(Math.round) as [number, number, number], share: lit ? e.n / lit : 0 })),
    });
  }
  return out;
}

function Lights({ ev, time, segments }: { ev: Evaluator; time: () => number; segments: Segment[] }) {
  const [cues, setCues] = useState<Cue[]>([]);
  const [next, setNext] = useState<{ name: string; in: number } | null>(null);
  useEffect(() => {
    const tick = () => {
      const t = time();
      setCues(upcoming(ev, t));
      const g = segments.find((s) => s.start > t + 0.05);
      setNext(g ? { name: g.name, in: g.start - t } : null);
    };
    tick();
    const id = window.setInterval(tick, 400);
    return () => clearInterval(id);
  }, [ev, time, segments]);
  return (
    <section className="hud-lights" aria-label="Lampu berikutnya">
      <h3>Lampu {AHEAD} detik ke depan</h3>
      <ol>
        {cues.map((c) => (
          <li key={c.at} title={c.colors.length ? c.colors.map((k) => `rgb(${k.rgb.join(', ')}) ${(k.share * 100).toFixed(0)}%`).join(', ') : 'Gelap'}>
            <span className="stack">
              {c.colors.length === 0 && <i className="dark" style={{ flexGrow: 1 }} />}
              {c.colors.map((k, j) => <i key={j} style={{ flexGrow: k.share, background: `rgb(${k.rgb.join(',')})` }} />)}
            </span>
            <small>{c.at === 0 ? 'kini' : `+${c.at}`}</small>
          </li>
        ))}
      </ol>
      {next && <p>Berikutnya <b>{next.name}</b> dalam {next.in.toFixed(0)} dtk</p>}
    </section>
  );
}

function Battery({ live }: { live: LiveStatus }) {
  const b = live.fleet.battery;
  const top = Math.max(1, ...b.hist);
  return (
    <section className="hud-battery" aria-label="Baterai armada">
      <h3>Baterai</h3>
      <p><b data-low={b.min < 20}>{live.fleet.n ? `${b.min}%` : '–'}</b> terendah, rata-rata {live.fleet.n ? `${b.avg}%` : '–'}</p>
      <div className="hist" role="img" aria-label={b.hist.map((v, i) => `${i * 10}–${i * 10 + 10}%: ${v} drone`).join(', ')}>
        {b.hist.map((v, i) => (
          <span key={i} title={`${i * 10}–${i * 10 + 10}%: ${v} drone`} data-low={i < 2}>
            <i style={{ height: `${v ? Math.max(6, (v / top) * 100) : 0}%` }} />
          </span>
        ))}
      </div>
      <div className="axis" aria-hidden><span>0%</span><span>100%</span></div>
    </section>
  );
}

export function Hud(p: { ev?: Evaluator | null; time?: () => number; segments?: Segment[]; live?: LiveStatus | null; drones: number }) {
  const fps = useFps();
  return (
    <div className="hud">
      <section className="hud-stats" aria-label="Kinerja tampilan">
        <p><b data-low={fps > 0 && fps < 30}>{fps || '–'}</b> fps</p>
        <p><b>{p.drones.toLocaleString('id-ID')}</b> drone</p>
      </section>
      {p.live && p.live.fleet.n > 0 && <Battery live={p.live} />}
      {p.ev && p.time && <Lights ev={p.ev} time={p.time} segments={p.segments ?? []} />}
    </div>
  );
}
