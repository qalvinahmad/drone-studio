import { Pause, Play, SkipBack } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { track, type Track } from '../music';
import { clock, player, usePlaying, useSpeed, useTime } from '../player';
import { attempt, selectScene, useApp } from '../store';
import type { ShowData } from '../types';

const ROWS = 48;

/** Partitur cahaya: baris adalah drone, kolom adalah waktu, isinya warna asli. */
function Score({ show }: { show: ShowData }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const cv = ref.current;
    if (!cv) return;
    const { n, frames } = show.info;
    const w = Math.min(1400, frames);
    const h = Math.min(ROWS, n);
    cv.width = w;
    cv.height = h;
    const g = cv.getContext('2d');
    if (!g) return;
    const im = g.createImageData(w, h);
    for (let x = 0; x < w; x++) {
      const f = Math.min(frames - 1, Math.floor(((x + 0.5) / w) * frames));
      for (let y = 0; y < h; y++) {
        const k = (f * n + Math.floor(((y + 0.5) / h) * n)) * 3;
        const o = (y * w + x) * 4;
        im.data[o] = show.col[k];
        im.data[o + 1] = show.col[k + 1];
        im.data[o + 2] = show.col[k + 2];
        im.data[o + 3] = 255;
      }
    }
    g.putImageData(im, 0, 0);
  }, [show]);
  return <canvas ref={ref} className="score" aria-hidden />;
}

function Wave({ file, duration }: { file: string; duration: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [t, setT] = useState<Track | null>(null);
  useEffect(() => {
    let live = true;
    setT(null);
    void attempt(async () => {
      const v = await track(file);
      if (live) setT(v);
    });
    return () => { live = false; };
  }, [file]);
  useEffect(() => {
    const cv = ref.current;
    const g = cv?.getContext('2d');
    if (!cv || !g) return;
    cv.width = 1400;
    cv.height = 40;
    g.clearRect(0, 0, 1400, 40);
    if (!t) return;
    g.fillStyle = '#7485d6';
    for (let x = 0; x < 1400; x += 2) {
      const s = ((x / 1400) * duration) / t.duration;
      if (s > 1) break;
      const v = t.peaks[Math.min(t.peaks.length - 1, Math.floor(s * t.peaks.length))] * 19;
      g.fillRect(x, 20 - v, 1.3, Math.max(1, v * 2));
    }
  }, [t, duration]);
  return <canvas ref={ref} className="wave" aria-hidden />;
}

export function Transport() {
  const t = useTime();
  const playing = usePlaying();
  const speed = useSpeed();
  return (
    <div className="transport">
      <button className="icon" aria-label="Kembali ke awal" title="Kembali ke awal" onClick={() => player.seek(0)}><SkipBack size={17} /></button>
      <button className="play" aria-label={playing ? 'Jeda' : 'Putar'} title={playing ? 'Jeda (spasi)' : 'Putar (spasi)'} onClick={player.toggle}>
        {playing ? <Pause size={18} /> : <Play size={18} />}
      </button>
      <output className="time" aria-label="Waktu">{clock(t)}<small> / {clock(player.duration)}</small></output>
      <select aria-label="Kecepatan putar" value={speed} onChange={(e) => player.setSpeed(Number(e.target.value))}>
        {[0.5, 1, 2, 4].map((v) => <option key={v} value={v}>{v}x</option>)}
      </select>
    </div>
  );
}

export function Timeline({ show, editable }: { show: ShowData; editable: boolean }) {
  const t = useTime();
  const scene = useApp((s) => s.scene);
  const scenes = useApp((s) => s.project?.scenes);
  const ref = useRef<HTMLDivElement>(null);
  const { duration, segments, report, music } = show.info;
  const pct = (v: number) => `${(v / duration) * 100}%`;
  const at = (x: number) => {
    const r = ref.current!.getBoundingClientRect();
    player.seek(((x - r.left) / r.width) * duration);
  };
  return (
    <div className="timeline">
      <Transport />
      <div className="lanes">
        <div className="segments">
          {segments.map((s, i) => {
            const id = editable && s.scene !== null ? scenes?.[s.scene]?.id : undefined;
            const main = s.kind === 'hold' || s.kind === 'show';
            return (
              <button
                key={i} className={`block ${s.kind}`} data-on={!!id && id === scene && main} tabIndex={main ? 0 : -1}
                style={{ left: pct(s.start), width: pct(s.end - s.start) }}
                title={`${s.name}, ${clock(s.start)} sampai ${clock(s.end)}`}
                onClick={() => { if (id) selectScene(id, false); player.seek(s.start + 0.01); }}
              >
                {main && s.name}
              </button>
            );
          })}
        </div>
        <div
          ref={ref} className="scrub" role="slider" tabIndex={0} aria-label="Posisi waktu"
          aria-valuemin={0} aria-valuemax={Math.round(duration)} aria-valuenow={Math.round(t)} aria-valuetext={clock(t)}
          onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); at(e.clientX); }}
          onPointerMove={(e) => { if (e.buttons & 1) at(e.clientX); }}
          onKeyDown={(e) => {
            const d = { ArrowLeft: -1, ArrowRight: 1, PageDown: -10, PageUp: 10 }[e.key];
            if (d) { e.preventDefault(); e.stopPropagation(); player.seek(player.t + d); }
            if (e.key === 'Home') player.seek(0);
            if (e.key === 'End') player.seek(duration);
          }}
        >
          <Score show={show} />
          {music && <Wave file={music.file} duration={duration} />}
          {report.issues.map((is, i) => (
            <i key={i} className={`flaw ${is.severity}`} style={{ left: pct(is.start), width: `max(3px, ${pct(is.end - is.start)})` }} />
          ))}
          <i className="head" style={{ left: pct(t) }} />
        </div>
      </div>
    </div>
  );
}
