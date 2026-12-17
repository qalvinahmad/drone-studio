import { useMemo, useRef, useState } from 'react';
import { clock, player, useTime } from '../player';
import type { ShowInfo } from '../types';

interface Spec {
  key: 'distance' | 'altitude' | 'speedXy' | 'speedZ' | 'acceleration';
  title: string;
  unit: string;
  limit: number;
  /** Nilai di bawah batas yang berbahaya (jarak). */
  floor?: boolean;
}

const W = 320;
const H = 92;

function Chart({ spec, t, v, duration }: { spec: Spec; t: number[]; v: (number | null)[]; duration: number }) {
  const now = useTime();
  const [hover, setHover] = useState<number | null>(null);
  const box = useRef<SVGSVGElement>(null);
  const top = useMemo(() => {
    const m = v.reduce<number>((a, x) => Math.max(a, x ?? 0), 0);
    // Jarak bisa sangat jauh; yang penting daerah di sekitar batas.
    return spec.floor ? Math.max(spec.limit * 1.6, Math.min(m, spec.limit * 3)) : Math.max(m, spec.limit) * 1.12;
  }, [v, spec]);
  const x = (s: number) => (s / duration) * W;
  const y = (k: number) => H - (Math.min(k, top) / top) * H;
  const path = useMemo(() => {
    let d = '';
    let pen = false;
    v.forEach((k, i) => {
      if (k === null) { pen = false; return; }
      d += `${pen ? 'L' : 'M'}${x(t[i]).toFixed(1)},${y(k).toFixed(1)}`;
      pen = true;
    });
    return d;
  }, [v, t, top, duration]);
  const near = (s: number) => {
    let i = t.findIndex((k) => k >= s);
    if (i < 0) i = t.length - 1;
    return i;
  };
  const i = hover ?? near(now);
  const val = v[i];
  const broken = val !== null && (spec.floor ? val < spec.limit * 0.995 : val > spec.limit * 1.02);
  const pick = (cx: number) => {
    const r = box.current!.getBoundingClientRect();
    return near(((cx - r.left) / r.width) * duration);
  };
  return (
    <figure className="chart">
      <figcaption>
        <span>{spec.title}</span>
        <span className="reading" data-bad={broken}>
          {val === null ? 'di darat' : `${val.toFixed(1)} ${spec.unit}`}
          <small>{clock(t[i])}</small>
        </span>
      </figcaption>
      <svg
        ref={box} viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img"
        aria-label={`${spec.title} sepanjang pertunjukan, batas ${spec.limit} ${spec.unit}`}
        onPointerMove={(e) => setHover(pick(e.clientX))} onPointerLeave={() => setHover(null)}
        onClick={(e) => player.seek(t[pick(e.clientX)])}
      >
        <line x1={0} x2={W} y1={H - 0.5} y2={H - 0.5} className="axis" />
        <line x1={0} x2={W} y1={y(spec.limit)} y2={y(spec.limit)} className="limit" />
        <path d={path} className="line" />
        <line x1={x(t[i])} x2={x(t[i])} y1={0} y2={H} className="cross" />
      </svg>
      <span className="limit-label" style={{ top: `calc(26px + ${(y(spec.limit) / H) * 100} * (100% - 26px) / 100)` }}>
        {spec.floor ? 'min' : 'maks'} {spec.limit} {spec.unit}
      </span>
    </figure>
  );
}

export function Charts({ info }: { info: ShowInfo }) {
  const { report: r, limits: l } = info;
  const specs: Spec[] = [
    { key: 'distance', title: 'Jarak terdekat', unit: 'm', limit: l.minDistance, floor: true },
    { key: 'altitude', title: 'Ketinggian', unit: 'm', limit: l.maxAltitude },
    { key: 'speedXy', title: 'Kecepatan mendatar', unit: 'm/dtk', limit: l.maxSpeedXy },
    { key: 'speedZ', title: 'Kecepatan vertikal', unit: 'm/dtk', limit: Math.max(l.maxSpeedUp, l.maxSpeedDown) },
    { key: 'acceleration', title: 'Percepatan', unit: 'm/dtk²', limit: l.maxAcceleration },
  ];
  return (
    <div className="charts">
      {specs.map((s) => <Chart key={s.key} spec={s} t={r.series.t} v={r.series[s.key]} duration={info.duration} />)}
    </div>
  );
}

export function Issues({ info }: { info: ShowInfo }) {
  const { issues } = info.report;
  if (!issues.length) return <p className="allclear">Semua batas aman terpenuhi sepanjang {clock(info.duration)}.</p>;
  return (
    <ul className="issues">
      {issues.slice(0, 60).map((is, i) => (
        <li key={i}>
          <button className={is.severity} onClick={() => { player.pause(); player.seek(is.at); }}>
            <span className="when">{clock(is.at)}</span>
            <span>
              {is.message}
              {is.drones.length > 0 && <small>Drone {is.drones.slice(0, 6).map((d) => d + 1).join(', ')}{is.drones.length > 6 && ` dan ${is.drones.length - 6} lainnya`}</small>}
            </span>
            <span className="tag">{is.severity === 'error' ? 'Bahaya' : 'Perhatian'}</span>
          </button>
        </li>
      ))}
      {issues.length > 60 && <li className="hint">{issues.length - 60} temuan lain tidak ditampilkan.</li>}
    </ul>
  );
}
