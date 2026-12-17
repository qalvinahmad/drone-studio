import {
  Check as Tick, CircleAlert, CircleDashed, Download, Home, LoaderCircle, Pause, PlaneLanding, Play, Radio, RotateCcw, TriangleAlert, Upload,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { AiPill } from '../components/AiPill';
import { Hud } from '../components/Hud';
import { Sky, liveFeed, type View } from '../components/Sky';
import type { Evaluator } from '../engine';
import { Check, HoldButton, Num, Seg } from '../components/ui';
import { clock } from '../player';
import { command, liveFrame, loadLive, useApp } from '../store';
import type { LiveStatus, Stage, Unit } from '../types';

const STATES = ['Belum dimuat', 'Siap', 'Terbang', 'Mendarat', 'Di darat', 'Mati', 'Tautan putus', 'Manual'];
const PHASE: Record<LiveStatus['phase'], string> = {
  standby: 'Siaga', countdown: 'Hitung mundur', running: 'Berjalan', returning: 'Pulang', finished: 'Selesai',
};

function StageIcon({ s }: { s: Stage['status'] }) {
  if (s === 'ok') return <Tick size={15} />;
  if (s === 'error') return <CircleAlert size={15} />;
  if (s === 'wait') return <LoaderCircle size={15} className="turn" />;
  return <CircleDashed size={15} />;
}

function Stages({ live }: { live: LiveStatus }) {
  const ready = live.phase === 'standby';
  const [bind, setBind] = useState('0.0.0.0:14550');
  return (
    <ol className="stages">
      {live.stages.map((s) => (
        <li key={s.id} data-status={s.status}>
          <StageIcon s={s.status} />
          <div>
            <b>{s.label}</b>
            <p>{s.detail}</p>
            {s.id === 'show' && s.status !== 'ok' && <button onClick={() => void loadLive()}>Muat dari Studio</button>}
            {s.id === 'venue' && s.status === 'todo' && ready && <button onClick={() => void command({ cmd: 'approveVenue', ok: true })}>Setujui lokasi</button>}
            {s.id === 'fleet' && (ready || live.phase === 'finished') && (
              <details>
                <summary>{live.backend === 'sim' ? 'Armada simulasi' : `MAVLink ${live.bind}`}</summary>
                {live.backend === 'mavlink'
                  ? <button onClick={() => void command({ cmd: 'backend', kind: 'sim' })}>Kembali ke simulasi</button>
                  : (
                    <>
                      <label className="stack">Alamat UDP<input value={bind} onChange={(e) => setBind(e.target.value)} spellCheck={false} /></label>
                      <button onClick={() => void command({ cmd: 'backend', kind: 'mavlink', bind })}><Radio size={14} />Hubungkan drone asli</button>
                    </>
                  )}
              </details>
            )}
            {s.id === 'upload' && s.status === 'todo' && ready && live.stages[1]?.status === 'ok' && <button onClick={() => void command({ cmd: 'upload' })}><Upload size={14} />Kirim ke drone</button>}
            {s.id === 'checklist' && (
              <div className="checklist">
                {live.checklist.map((c) => <Check key={c.id} label={c.label} value={c.ok} disabled={!ready} onChange={(ok) => void command({ cmd: 'check', id: c.id, ok })} />)}
              </div>
            )}
          </div>
        </li>
      ))}
    </ol>
  );
}

function Launch({ live }: { live: LiveStatus }) {
  const [secs, setSecs] = useState(20);
  const ready = live.stages.every((s) => s.status === 'ok' || s.id === 'authorize');
  if (live.phase === 'countdown') return <button className="danger big" onClick={() => void command({ cmd: 'cancel' })}>Batalkan peluncuran</button>;
  if (live.phase === 'finished') return <button className="primary big" onClick={() => void command({ cmd: 'reset' })}><RotateCcw size={16} />Siapkan ulang</button>;
  if (live.phase !== 'standby') return null;
  if (!live.authorized) {
    return (
      <HoldButton
        className="big go" ms={1200} disabled={!ready} label={ready ? 'Tahan untuk mengotorisasi' : 'Selesaikan semua tahap dulu'}
        onDone={() => void command({ cmd: 'authorize', ok: true })}
      />
    );
  }
  return (
    <div className="launch">
      <Num label="Hitung mundur" unit="dtk" min={10} max={600} step={5} value={secs} onChange={setSecs} />
      <HoldButton className="big go" ms={1200} label="Tahan untuk meluncurkan" onDone={() => void command({ cmd: 'start', countdown: secs })} />
      <button className="quiet" onClick={() => void command({ cmd: 'authorize', ok: false })}>Cabut otorisasi</button>
    </div>
  );
}

function Emergency({ live, picked }: { live: LiveStatus; picked: number[] }) {
  const run = live.phase === 'running' && !live.returning;
  const fly = live.phase === 'running' || live.phase === 'returning';
  const units = picked.length ? picked : null;
  const who = picked.length ? `${picked.length} drone terpilih` : 'semua';
  return (
    <div className="emergency">
      {live.holding && run
        ? <button className="big" onClick={() => void command({ cmd: 'resume' })}><Play size={16} />Lanjutkan</button>
        : <button className="big" disabled={!run} onClick={() => void command({ cmd: 'hold' })}><Pause size={16} />Tahan</button>}
      <button className="big" disabled={!run} onClick={() => void command({ cmd: 'return' })}><Home size={16} />Pulang aman</button>
      <HoldButton className="warn" ms={800} disabled={!fly} label={`Turun di tempat, ${who}`} onDone={() => void command({ cmd: 'land', units })} />
      <HoldButton className="kill" ms={2000} disabled={!fly && live.phase !== 'countdown'} label={`Matikan motor, ${who}`} onDone={() => void command({ cmd: 'kill', units, confirm: 'MATIKAN' })} />
    </div>
  );
}

const FAULTS: [string, string][] = [['gnss', 'Jamming GNSS'], ['spoof', 'Spoofing GNSS'], ['link', 'Tautan putus'], ['battery', 'Baterai lemah'], ['motor', 'Motor gagal']];

function Drill({ live, picked }: { live: LiveStatus; picked: number[] }) {
  if (live.backend !== 'sim' || !live.units.length) return null;
  return (
    <details className="drill">
      <summary>Latihan gangguan</summary>
      <p className="hint">{picked.length ? `Dikenakan pada ${picked.length} drone terpilih.` : 'Pilih drone di tabel armada dulu.'}</p>
      <div className="row">
        {FAULTS.map(([fault, label]) => <button key={fault} disabled={!picked.length} onClick={() => void command({ cmd: 'inject', fault, units: picked })}>{label}</button>)}
        <button className="quiet" onClick={() => void command({ cmd: 'clearFaults' })}>Pulihkan semua</button>
      </div>
      <Num label="Angin" unit="m/dtk" min={0} max={20} slider value={live.wind} onChange={(speed) => void command({ cmd: 'wind', speed })} />
    </details>
  );
}

const ROW = 30;

function Fleet({ live, picked, setPicked }: { live: LiveStatus; picked: ReadonlySet<number>; setPicked: (s: Set<number>) => void }) {
  const [only, setOnly] = useState<'all' | 'bad'>('all');
  const [scroll, setScroll] = useState(0);
  const anchor = useRef<number | null>(null);
  const bad = (u: Unit) => !!u.problem || u.state >= 5 || u.fix < 3 || u.battery < 20 || u.deviation > 4;
  const rows = live.units.map((u) => [u, u.i] as const).filter(([u]) => only === 'all' || bad(u));
  const faulty = live.units.filter(bad).length;
  const first = Math.max(0, Math.floor(scroll / ROW) - 4);
  const seen = rows.slice(first, first + 22);
  const click = (e: React.MouseEvent | React.ChangeEvent, k: number, i: number) => {
    const s = new Set(picked);
    const shift = (e.nativeEvent as MouseEvent).shiftKey;
    if (shift && anchor.current !== null) {
      const [a, b] = [Math.min(anchor.current, k), Math.max(anchor.current, k)];
      rows.slice(a, b + 1).forEach(([, j]) => s.add(j));
    } else if (s.has(i)) s.delete(i);
    else s.add(i);
    anchor.current = k;
    setPicked(s);
  };
  return (
    <section className="fleet" aria-label="Armada">
      <header>
        <h2>Armada</h2>
        <Seg label="Saring" value={only} onChange={setOnly} options={[['all', live.partial ? `Perlu perhatian ${live.units.length}` : `Semua ${live.units.length}`], ['bad', `Bermasalah ${faulty}`]]} />
        {live.partial && <span className="hint">{live.fleet.n.toLocaleString('id-ID')} drone: tabel hanya memuat yang perlu perhatian (maks. 500)</span>}
        <span className="spacer" />
        {picked.size > 0 && <><span>{picked.size} dipilih</span><button className="quiet" onClick={() => setPicked(new Set())}>Kosongkan</button></>}
        <button className="quiet" disabled={!rows.length} onClick={() => setPicked(new Set(rows.map((r) => r[1])))}>Pilih semua</button>
      </header>
      <div className="grid head" aria-hidden>
        <span /><span>Drone</span><span>Keadaan</span><span>Mode</span><span>Baterai</span><span>GNSS</span><span>Tinggi</span><span>Kecepatan</span><span>Simpangan</span><span>Keterangan</span>
      </div>
      <div className="rows" onScroll={(e) => setScroll(e.currentTarget.scrollTop)}>
        {rows.length === 0 && <p className="empty">{live.units.length ? 'Tidak ada drone bermasalah.' : live.backend === 'mavlink' ? 'Menunggu drone. Arahkan keluaran MAVLink setiap drone ke alamat komputer ini.' : 'Armada muncul setelah pertunjukan dimuat.'}</p>}
        <div style={{ height: rows.length * ROW, position: 'relative' }}>
          {seen.map(([u, i], j) => {
            const k = first + j;
            return (
              <label key={u.id} className="grid" data-on={picked.has(i)} data-bad={bad(u)} style={{ position: 'absolute', top: k * ROW, height: ROW, left: 0, right: 0 }}>
                <input type="checkbox" checked={picked.has(i)} aria-label={`Pilih drone ${u.id}`} onChange={(e) => click(e, k, i)} />
                <b>{u.id}</b>
                <span className={`state s${u.state}`}>{STATES[u.state]}</span>
                <span>{u.mode}</span>
                <span data-low={u.battery < 20}><i className="bar" style={{ '--v': `${u.battery}%` } as React.CSSProperties} />{u.battery}%</span>
                <span data-low={u.fix < 3}>{u.fix >= 6 ? 'RTK' : u.fix >= 5 ? 'RTK float' : u.fix >= 3 ? '3D' : 'Hilang'} {u.sats}</span>
                <span>{u.alt.toFixed(1)} m</span>
                <span>{u.speed.toFixed(1)}</span>
                <span data-low={u.deviation > 4}>{u.deviation.toFixed(1)} m</span>
                <span className="note">{u.problem ?? ''}</span>
              </label>
            );
          })}
        </div>
      </div>
    </section>
  );
}

/** Musik di perangkat operator mengikuti jam pertunjukan, bukan sebaliknya. */
function useLiveMusic(live: LiveStatus, file: string | null, on: boolean) {
  const audio = useRef<HTMLAudioElement | null>(null);
  useEffect(() => {
    if (!file || !on) return;
    const a = new Audio(`/api/music/${file}`);
    a.preload = 'auto';
    audio.current = a;
    return () => { a.pause(); audio.current = null; };
  }, [file, on]);
  useEffect(() => {
    const a = audio.current;
    if (!a) return;
    if (live.phase === 'running' && live.rate > 0.98) {
      if (Math.abs(a.currentTime - live.clock) > 0.25 && live.clock < (a.duration || Infinity)) a.currentTime = live.clock;
      if (a.paused && !a.ended) a.play().catch(() => undefined);
    } else if (!a.paused) a.pause();
  }, [live, on]);
}

/** Show time of the latest telemetry frame. */
const liveTime = () => liveFrame.current?.clock ?? 0;

export function Operator() {
  const { live, show, linked } = useApp();
  const [view, setView] = useState<View>('angle');
  const [paint, setPaint] = useState<'state' | 'light'>('state');
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [sound, setSound] = useState(true);
  const n = live?.fleet.n ?? 0;
  useEffect(() => setPicked(new Set()), [n, live?.show?.revision]);
  const feed = useMemo(() => (n ? liveFeed(n, paint === 'state', picked) : null), [n, paint, picked]);
  const same = !!live?.show && live.show.revision === show?.info.revision;
  if (!live) return <p className="empty center">Menghubungkan ke mesin kendali…</p>;
  return <Console {...{ live, linked, feed, view, setView, paint, setPaint, picked, setPicked, sound, setSound, same }} music={same ? show?.info.music?.file ?? null : null} ev={show?.eval ?? null} />;
}

function Console(p: {
  live: LiveStatus; linked: boolean; feed: ReturnType<typeof liveFeed> | null; view: View; setView: (v: View) => void;
  paint: 'state' | 'light'; setPaint: (v: 'state' | 'light') => void; picked: Set<number>; setPicked: (s: Set<number>) => void;
  sound: boolean; setSound: (v: boolean) => void; same: boolean; music: string | null; ev: Evaluator | null;
}) {
  const { live, picked } = p;
  useLiveMusic(live, p.music, p.sound);
  const ids = [...picked];
  const s = live.show;
  const seg = s?.segments.find((g) => live.clock < g.end);
  const main = live.phase === 'countdown' ? `-${clock(Math.ceil(live.countdown))}` : clock(live.clock);
  const close = live.closest !== null && s && live.closest < s.minDistance * 0.7;
  return (
    <div className="operator">
      <aside className="left">
        <Stages live={live} />
        {s && !p.same && live.phase === 'standby' && (
          <div className="stale"><p>Rancangan di Studio berbeda dengan yang dimuat di sini.</p><button onClick={() => void loadLive()}>Muat ulang</button></div>
        )}
      </aside>
      <main>
        <Sky
          feed={p.feed} view={p.view} bodies label="Posisi armada langsung" radius={s?.radius ?? 150} ceiling={s?.maxAltitude ?? 120}
          height={Math.min(s?.maxAltitude ?? 80, 90)} reach={60}
        />
        <div className="overlay top">
          <Seg label="Sudut pandang" value={p.view} onChange={p.setView} options={[['angle', 'Miring'], ['top', 'Atas'], ['side', 'Samping'], ['audience', 'Penonton']]} />
          <Seg label="Warna drone" value={p.paint} onChange={p.setPaint} options={[['state', 'Status'], ['light', 'Lampu']]} />
        </div>
        <Hud live={live} drones={live.fleet.n} ev={p.same ? p.ev : null} time={liveTime} segments={s?.segments} />
        {!p.linked && <div className="lost" role="alert"><TriangleAlert size={18} />Tampilan terputus dari mesin kendali. Data di layar sudah lama.</div>}
        <AiPill />
      </main>
      <aside className="right">
        <div className="clockface" data-phase={live.phase} data-held={live.holding}>
          <output aria-label="Jam pertunjukan">{main}</output>
          <p>
            <b>{live.holding && live.phase === 'running' ? (live.rate > 0 ? 'Melambat' : 'Ditahan') : PHASE[live.phase]}</b>
            {live.phase === 'running' && seg && <span>{seg.name}</span>}
            {live.phase === 'returning' && live.returnLeft !== null && <span>tiba dalam {clock(live.returnLeft)}</span>}
          </p>
          <dl>
            <div data-bad={close}><dt>Jarak terdekat</dt><dd>{live.closest === null ? '–' : `${live.closest.toFixed(1)} m`}</dd></div>
            <div><dt>Di udara</dt><dd>{live.fleet.air.toLocaleString('id-ID')}</dd></div>
            <div><dt>Eksekusi</dt><dd>{live.exec === 'onboard' ? 'Onboard' : live.exec === 'stream' ? 'Streaming' : 'Simulasi'}</dd></div>
          </dl>
        </div>
        <Launch live={live} />
        <Emergency live={live} picked={ids} />
        <div className="opts">
          <Check label="Tahan otomatis bila GNSS terganggu massal" value={live.autoHold} onChange={(autoHold) => void command({ cmd: 'policy', autoHold })} />
          {p.music && <Check label="Putar musik dari komputer ini" value={p.sound} onChange={p.setSound} />}
        </div>
        <Drill live={live} picked={ids} />
        <section className="alerts" aria-label="Catatan" aria-live="polite">
          <header><h2>Catatan</h2><span className="spacer" /><a className="button quiet" href="/api/export/log" download><Download size={14} />Unduh</a></header>
          <ul>
            {live.alerts.map((a) => (
              <li key={a.id} className={a.level}>
                {a.level === 'critical' ? <CircleAlert size={14} /> : a.level === 'warning' ? <TriangleAlert size={14} /> : a.text.includes('mendarat') ? <PlaneLanding size={14} /> : <Tick size={14} />}
                <span>{a.text}</span>
                <time>{new Date(a.time).toLocaleTimeString('id-ID')}</time>
              </li>
            ))}
          </ul>
        </section>
      </aside>
      <Fleet live={live} picked={picked} setPicked={p.setPicked} />
    </div>
  );
}
