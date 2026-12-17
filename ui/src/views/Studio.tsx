import {
  ArrowDown, ArrowUp, Copy, Download, FileUp, FolderOpen, ImageUp, Music2, Plus, Redo2, Send, Trash2, Undo2,
} from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { api } from '../api';
import { Charts, Issues } from '../components/Charts';
import { AiPill } from '../components/AiPill';
import { Hud } from '../components/Hud';
import { Sky, showFeed, type View } from '../components/Sky';
import { Timeline } from '../components/Timeline';
import { Check, Color, Dialog, Field, Num, Seg, Select, Text } from '../components/ui';
import { detectBeat } from '../music';
import { clock, player } from '../player';

const playerTime = () => player.t;
import {
  addScene, attempt, deleteProject, edit, editScene, importShow, loadLive, moveScene, newProject, openProject, redo,
  removeScene, selectScene, toast, undo, useApp,
} from '../store';
import type { LightKind, MotionKind, Project, Scene, Shape } from '../types';

const SHAPES: [Shape['type'], string][] = [
  ['sphere', 'Bola'], ['ring', 'Cincin'], ['disc', 'Cakram'], ['grid', 'Kisi'], ['cube', 'Kubus'], ['helix', 'Pusaran'],
  ['heart', 'Hati'], ['star', 'Bintang'], ['wave', 'Ombak'], ['text', 'Teks'], ['image', 'Gambar'],
];
const MOTIONS: [MotionKind, string][] = [
  ['still', 'Diam'], ['spin', 'Berputar'], ['wave', 'Bergelombang'], ['breathe', 'Mengembang'], ['drift', 'Berayun'],
];
const LIGHTS: [LightKind, string][] = [
  ['solid', 'Satu warna'], ['vertical', 'Gradasi tegak'], ['horizontal', 'Gradasi mendatar'], ['radial', 'Riak dari tengah'],
  ['rainbow', 'Pelangi'], ['twinkle', 'Kelap-kelip'], ['pulse', 'Denyut'], ['chase', 'Sapuan'], ['image', 'Warna gambar'],
];
const shapeName = (t: Shape['type']) => SHAPES.find((s) => s[0] === t)?.[1] ?? t;

function makeShape(t: Shape['type']): Shape {
  if (t === 'heart' || t === 'star') return { type: t, fill: t === 'heart' };
  if (t === 'text') return { type: t, value: 'HALO' };
  if (t === 'image') return { type: t, points: [] };
  return { type: t };
}

/** Tombol pemilih berkas yang tetap bisa dijangkau papan ketik. */
function Pick(p: { accept: string; label: string; icon?: React.ReactNode; className?: string; onFile: (f: File) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  return (
    <>
      <button className={p.className} onClick={() => ref.current?.click()}>{p.icon}{p.label}</button>
      <input
        ref={ref} type="file" accept={p.accept} hidden
        onChange={(e) => { const f = e.target.files?.[0]; if (f) p.onFile(f); e.target.value = ''; }}
      />
    </>
  );
}

function SceneList({ project }: { project: Project }) {
  const scene = useApp((s) => s.scene);
  const segs = useApp((s) => s.show?.info.segments);
  return (
    <section className="scenes">
      <header>
        <h2>Babak</h2>
        <button className="quiet" onClick={() => addScene()}><Plus size={15} />Tambah</button>
      </header>
      {project.scenes.length === 0 && (
        <p className="empty">Belum ada babak. Tambahkan formasi pertama; lepas landas dan mendarat dibuat otomatis.</p>
      )}
      <ol>
        {project.scenes.map((s, i) => {
          const seg = segs?.find((g) => g.scene === i && g.kind === 'hold');
          return (
            <li
              key={s.id} data-on={s.id === scene} draggable
              onDragStart={(e) => e.dataTransfer.setData('text/x-scene', s.id)}
              onDragOver={(e) => { if (e.dataTransfer.types.includes('text/x-scene')) e.preventDefault(); }}
              onDrop={(e) => { const id = e.dataTransfer.getData('text/x-scene'); if (id) moveScene(id, i); }}
            >
              <button className="pick" aria-pressed={s.id === scene} onClick={() => selectScene(s.id)}>
                <i style={{ background: s.light.kind === 'rainbow' ? 'conic-gradient(#f55,#fd5,#5f8,#5df,#75f,#f5c,#f55)' : `linear-gradient(135deg, ${s.light.a}, ${['solid', 'image'].includes(s.light.kind) ? s.light.a : s.light.b})` }} />
                <span><b>{s.name}</b><small>{shapeName(s.shape.type)}{seg && `, mulai ${clock(seg.start)}`}</small></span>
              </button>
              {s.id === scene && (
                <span className="tools">
                  <button className="icon" title="Naikkan" aria-label="Naikkan" disabled={i === 0} onClick={() => moveScene(s.id, i - 1)}><ArrowUp size={14} /></button>
                  <button className="icon" title="Turunkan" aria-label="Turunkan" disabled={i === project.scenes.length - 1} onClick={() => moveScene(s.id, i + 1)}><ArrowDown size={14} /></button>
                  <button className="icon" title="Gandakan" aria-label="Gandakan" onClick={() => addScene(s)}><Copy size={14} /></button>
                  <button className="icon" title="Hapus" aria-label="Hapus" onClick={() => removeScene(s.id)}><Trash2 size={14} /></button>
                </span>
              )}
            </li>
          );
        })}
      </ol>
    </section>
  );
}

function ShapeFields({ scene: s }: { scene: Scene }) {
  const [file, setFile] = useState<File | null>(null);
  const [invert, setInvert] = useState(false);
  const read = (f: File, inv: boolean) =>
    attempt(async () => {
      const points = await api.image(f, inv);
      setFile(f);
      setInvert(inv);
      editScene(s.id, { shape: { type: 'image', points }, light: { ...s.light, kind: 'image' } });
    });
  return (
    <>
      <Select
        label="Bentuk" value={s.shape.type} options={SHAPES}
        onChange={(t) => {
          const light = t !== 'image' && s.light.kind === 'image' ? { ...s.light, kind: 'solid' as const } : s.light;
          editScene(s.id, { shape: makeShape(t), light });
        }}
      />
      {s.shape.type === 'text' && (
        <Text label="Teks" max={40} value={s.shape.value} onChange={(value) => editScene(s.id, { shape: { type: 'text', value } }, 'text')} />
      )}
      {(s.shape.type === 'heart' || s.shape.type === 'star') && (
        <Check label="Isi bagian dalam" value={s.shape.fill} onChange={(fill) => editScene(s.id, { shape: { type: s.shape.type as 'heart', fill } })} />
      )}
      {s.shape.type === 'image' && (
        <div className="imagepick">
          <Pick accept="image/png,image/jpeg,image/webp" icon={<ImageUp size={15} />} label={s.shape.points.length ? 'Ganti gambar' : 'Pilih gambar'} onFile={(f) => void read(f, false)} />
          {file && <Check label="Balik objek dan latar" value={invert} onChange={(v) => void read(file, v)} />}
          <p className="hint">{s.shape.points.length ? 'Titik diambil dari objek yang menonjol dari latar.' : 'Logo dengan latar polos atau transparan memberi hasil terbaik.'}</p>
        </div>
      )}
    </>
  );
}

const DEFAULT_AMOUNT: Record<MotionKind, number> = { still: 1, spin: 0.5, wave: 4, breathe: 15, drift: 6 };

function SceneInspector({ scene: s }: { scene: Scene }) {
  const set = (patch: Partial<Scene>, key = '') => editScene(s.id, patch, key);
  const two = !['solid', 'rainbow', 'image'].includes(s.light.kind);
  return (
    <div className="inspector" key={s.id}>
      <Text label="Nama babak" value={s.name} onChange={(name) => set({ name }, 'name')} />
      <h3>Formasi</h3>
      <ShapeFields scene={s} />
      <Field label="Ukuran">
        <Seg label="Ukuran" value={s.size === null ? 'auto' : 'manual'} options={[['auto', 'Otomatis'], ['manual', 'Manual']]} onChange={(v) => set({ size: v === 'auto' ? null : 60 })} />
      </Field>
      {s.size !== null
        ? <Num label="Sisi terpanjang" unit="m" min={5} max={400} slider value={s.size} onChange={(size) => set({ size }, 'size')} />
        : <p className="hint">Serapat mungkin dalam jarak aman antar drone.</p>}
      <Num label="Ketinggian pusat" unit="m" min={5} max={300} slider value={s.altitude} onChange={(altitude) => set({ altitude }, 'alt')} />
      <Num label="Arah putar" unit="°" min={-180} max={180} step={5} slider value={s.yaw} onChange={(yaw) => set({ yaw }, 'yaw')} />
      <Num label="Kemiringan" unit="°" min={0} max={90} step={5} slider value={s.tilt} onChange={(tilt) => set({ tilt }, 'tilt')} hint="0 tegak menghadap penonton, 90 rebah." />
      <div className="pair">
        <Num label="Geser kanan" unit="m" min={-300} max={300} value={s.x} onChange={(x) => set({ x }, 'x')} />
        <Num label="Geser menjauh" unit="m" min={-300} max={300} value={s.y} onChange={(y) => set({ y }, 'y')} />
      </div>
      <h3>Waktu</h3>
      <Num label="Tampil selama" unit="dtk" min={0} max={120} step={0.5} slider value={s.hold} onChange={(hold) => set({ hold }, 'hold')} />
      <Field label="Transisi masuk">
        <Seg label="Transisi masuk" value={s.transition === null ? 'auto' : 'manual'} options={[['auto', 'Tercepat'], ['manual', 'Atur']]} onChange={(v) => set({ transition: v === 'auto' ? null : 20 })} />
      </Field>
      {s.transition !== null && <Num label="Lama transisi" unit="dtk" min={1} max={120} step={0.5} slider value={s.transition} onChange={(transition) => set({ transition }, 'tr')} />}
      <Num label="Pusaran saat masuk" unit="putaran" min={-2} max={2} slider value={s.swirl} onChange={(swirl) => set({ swirl: Math.round(swirl) }, 'swirl')} />
      <Check label="Padamkan lampu saat transisi" value={s.blackout} onChange={(blackout) => set({ blackout })} />
      <h3>Gerakan</h3>
      <Select label="Jenis" value={s.motion.kind} options={MOTIONS} onChange={(kind) => set({ motion: { ...s.motion, kind, amount: DEFAULT_AMOUNT[kind] } })} />
      {s.motion.kind === 'spin' && <Num label="Jumlah putaran" unit="x" min={-4} max={4} step={0.25} slider value={s.motion.amount} onChange={(amount) => set({ motion: { ...s.motion, amount } }, 'amt')} />}
      {(s.motion.kind === 'wave' || s.motion.kind === 'drift') && <Num label="Besar gerakan" unit="m" min={0.5} max={30} step={0.5} slider value={s.motion.amount} onChange={(amount) => set({ motion: { ...s.motion, amount } }, 'amt')} />}
      {s.motion.kind === 'breathe' && <Num label="Mengembang" unit="%" min={1} max={80} slider value={s.motion.amount} onChange={(amount) => set({ motion: { ...s.motion, amount } }, 'amt')} />}
      {['wave', 'breathe', 'drift'].includes(s.motion.kind) && <Num label="Pengulangan" unit="x" min={1} max={10} slider value={s.motion.cycles} onChange={(cycles) => set({ motion: { ...s.motion, cycles: Math.round(cycles) } }, 'cyc')} />}
      <h3>Cahaya</h3>
      <Select
        label="Efek" value={s.light.kind} onChange={(kind) => set({ light: { ...s.light, kind } })}
        options={LIGHTS.filter(([k]) => k !== 'image' || s.shape.type === 'image')}
      />
      {!['rainbow', 'image'].includes(s.light.kind) && <Color label={two ? 'Warna pertama' : 'Warna'} value={s.light.a} onChange={(a) => set({ light: { ...s.light, a } }, 'a')} />}
      {two && <Color label="Warna kedua" value={s.light.b} onChange={(b) => set({ light: { ...s.light, b } }, 'b')} />}
      {['radial', 'rainbow', 'twinkle', 'pulse', 'chase'].includes(s.light.kind) && <Num label="Kecepatan" unit="/dtk" min={0} max={3} step={0.05} slider value={s.light.speed} onChange={(speed) => set({ light: { ...s.light, speed } }, 'sp')} />}
    </div>
  );
}

function MusicFields({ project: p }: { project: Project }) {
  const [busy, setBusy] = useState(false);
  const pick = (f: File) =>
    attempt(async () => {
      const music = await api.music(f);
      edit((q) => ({ ...q, music }));
    });
  const beat = async () => {
    if (!p.music) return;
    setBusy(true);
    await attempt(async () => {
      const b = await detectBeat(p.music!.file);
      edit((q) => ({ ...q, beat: { ...q.beat, ...b, snap: q.beat.snap === 'off' ? 'bar' : q.beat.snap } }));
      toast(`Tempo terdeteksi ${b.bpm} BPM. Dengarkan dan koreksi bila perlu.`);
    });
    setBusy(false);
  };
  return (
    <>
      <h3>Musik</h3>
      <div className="row">
        <Pick accept="audio/*,.mp3,.m4a,.wav,.ogg,.flac" icon={<Music2 size={15} />} label={p.music ? 'Ganti musik' : 'Pilih musik'} onFile={(f) => void pick(f)} />
        {p.music && <button className="quiet" onClick={() => edit((q) => ({ ...q, music: null }))}>Lepas</button>}
      </div>
      {p.music && <p className="hint">{p.music.name}, mulai bersama lepas landas</p>}
      {p.music && <button onClick={() => void beat()} disabled={busy}>{busy ? 'Mendengarkan…' : 'Deteksi tempo'}</button>}
      <div className="pair">
        <Num label="Tempo" unit="BPM" min={0} max={300} step={0.25} value={p.beat.bpm} onChange={(bpm) => edit((q) => ({ ...q, beat: { ...q.beat, bpm: bpm > 0 ? Math.max(20, bpm) : 0 } }), 'bpm')} />
        <Num label="Ketukan pertama" unit="dtk" min={0} max={60} step={0.01} value={p.beat.offset} onChange={(offset) => edit((q) => ({ ...q, beat: { ...q.beat, offset } }), 'off')} />
      </div>
      <Select label="Formasi terbentuk tepat pada" value={p.beat.snap} options={[['off', 'Kapan saja'], ['beat', 'Ketukan'], ['bar', 'Birama (4 ketukan)']]} onChange={(snap) => edit((q) => ({ ...q, beat: { ...q.beat, snap } }))} />
    </>
  );
}

function ShowInspector({ project: p }: { project: Project }) {
  const lim = (k: keyof Project['limits']) => (v: number) => edit((q) => ({ ...q, limits: { ...q.limits, [k]: v } }), k);
  const ven = (k: keyof Project['venue'], v: number | string) => edit((q) => ({ ...q, venue: { ...q.venue, [k]: v } }), k);
  return (
    <div className="inspector">
      <Text label="Nama pertunjukan" value={p.name} onChange={(name) => edit((q) => ({ ...q, name }), 'pname')} />
      <Num label="Jumlah drone" min={1} max={2000} value={p.drones} slider onChange={(v) => edit((q) => ({ ...q, drones: Math.round(v) }), 'n')} />
      <MusicFields project={p} />
      <h3>Landasan</h3>
      <div className="pair">
        <Num label="Jarak antar drone" unit="m" min={0.5} max={20} step={0.1} value={p.pad.spacing} onChange={(spacing) => edit((q) => ({ ...q, pad: { ...q.pad, spacing } }), 'sp')} />
        <Num label="Kolom" min={0} max={200} value={p.pad.columns} onChange={(v) => edit((q) => ({ ...q, pad: { ...q.pad, columns: Math.round(v) } }), 'col')} hint="0 otomatis" />
      </div>
      <Num label="Ketinggian lepas landas" unit="m" min={2} max={60} value={p.pad.takeoffAltitude} onChange={(takeoffAltitude) => edit((q) => ({ ...q, pad: { ...q.pad, takeoffAltitude } }), 'to')} />
      <h3>Lokasi</h3>
      <Text label="Nama tempat" value={p.venue.name} onChange={(v) => ven('name', v)} />
      <div className="pair">
        <Num label="Lintang" min={-90} max={90} step={0.0001} digits={7} value={p.venue.lat} onChange={(v) => ven('lat', v)} />
        <Num label="Bujur" min={-180} max={180} step={0.0001} digits={7} value={p.venue.lon} onChange={(v) => ven('lon', v)} />
      </div>
      <div className="pair">
        <Num label="Arah pandang" unit="°" min={0} max={360} value={p.venue.heading} onChange={(v) => ven('heading', v)} />
        <Num label="Radius geofence" unit="m" min={10} max={2000} step={5} value={p.venue.radius} onChange={(v) => ven('radius', v)} />
      </div>
      <p className="hint">Titik ini menjadi tengah landasan. Arah pandang adalah azimut kompas dari penonton ke landasan.</p>
      <h3>Batas aman</h3>
      <div className="pair">
        <Num label="Jarak minimum" unit="m" min={0.5} max={15} step={0.1} value={p.limits.minDistance} onChange={lim('minDistance')} />
        <Num label="Tinggi maksimum" unit="m" min={5} max={500} step={5} value={p.limits.maxAltitude} onChange={lim('maxAltitude')} />
        <Num label="Mendatar" unit="m/dtk" min={1} max={20} step={0.5} value={p.limits.maxSpeedXy} onChange={lim('maxSpeedXy')} />
        <Num label="Percepatan" unit="m/dtk²" min={0.5} max={10} step={0.5} value={p.limits.maxAcceleration} onChange={lim('maxAcceleration')} />
        <Num label="Naik" unit="m/dtk" min={0.5} max={10} step={0.5} value={p.limits.maxSpeedUp} onChange={lim('maxSpeedUp')} />
        <Num label="Turun" unit="m/dtk" min={0.5} max={10} step={0.5} value={p.limits.maxSpeedDown} onChange={lim('maxSpeedDown')} />
        <Num label="Tinggi minimum" unit="m" min={0} max={50} value={p.limits.minAltitude} onChange={lim('minAltitude')} />
        <Num label="Lama terbang" unit="mnt" min={1} max={60} value={p.limits.maxFlightTime / 60} onChange={(v) => lim('maxFlightTime')(v * 60)} />
      </div>
    </div>
  );
}

function Projects({ onClose }: { onClose: () => void }) {
  const { projects, project } = useApp();
  const [sure, setSure] = useState<string | null>(null);
  return (
    <Dialog title="Buka pertunjukan" onClose={onClose}>
      <ul className="projects">
        {projects.map((p) => (
          <li key={p.id}>
            <button className="pick" aria-current={p.id === project?.id} onClick={() => { void attempt(() => openProject(p.id)); onClose(); }}>
              <b>{p.name}</b><small>{p.drones} drone, {p.scenes} babak</small>
            </button>
            {sure === p.id
              ? <button className="danger" onClick={() => { setSure(null); void attempt(() => deleteProject(p.id)); }}>Hapus permanen</button>
              : <button className="icon" aria-label={`Hapus ${p.name}`} title="Hapus" onClick={() => setSure(p.id)}><Trash2 size={15} /></button>}
          </li>
        ))}
      </ul>
      <div className="row">
        <button className="primary" onClick={() => { void attempt(newProject); onClose(); }}><Plus size={15} />Pertunjukan baru</button>
        <Pick accept=".skyc" icon={<FileUp size={15} />} label="Buka berkas .skyc" onFile={(f) => { void attempt(() => importShow(f)); onClose(); }} />
      </div>
    </Dialog>
  );
}

export function Studio() {
  const { project, show, scene: sid, past, future } = useApp();
  const [view, setView] = useState<View>('audience');
  const [chosen, setPanel] = useState<'scene' | 'show' | 'safety'>('scene');
  const [dialog, setDialog] = useState(false);
  const feed = useMemo(() => (show ? showFeed(show, true) : null), [show]);
  const scene = project?.scenes.find((s) => s.id === sid);
  const panel = project ? chosen : 'safety';
  const errors = show?.info.report.issues.filter((i) => i.severity === 'error').length ?? 0;
  return (
    <div className="studio">
      <aside className="left">
        <div className="toolbar">
          <button onClick={() => setDialog(true)}><FolderOpen size={15} />Buka</button>
          <span className="spacer" />
          <button className="icon" aria-label="Urungkan" title="Urungkan (Cmd+Z)" disabled={!past.length} onClick={undo}><Undo2 size={16} /></button>
          <button className="icon" aria-label="Ulangi" title="Ulangi (Shift+Cmd+Z)" disabled={!future.length} onClick={redo}><Redo2 size={16} /></button>
        </div>
        {project
          ? <SceneList project={project} />
          : <p className="empty">Berkas .skyc bisa diputar, diperiksa, dan diterbangkan, tetapi formasinya tidak bisa disunting. Buka proyek untuk menyunting.</p>}
        <div className="exports">
          <h2>Ekspor</h2>
          <div className="row">
            <a className="button" href="/api/export/skyc" download><Download size={15} />Skybrush .skyc</a>
            <a className="button" href="/api/export/csv" download><Download size={15} />CSV</a>
          </div>
        </div>
      </aside>
      <main>
        <Sky
          feed={feed} view={view} bodies label="Pratinjau 3D pertunjukan"
          radius={show?.info.venue.radius ?? 150} ceiling={show?.info.limits.maxAltitude ?? 120}
          height={show?.info.report.maxAltitude ?? 60} reach={show?.info.report.maxRadius ?? 60}
        />
        {show && <Hud drones={show.info.n} ev={show.eval} time={playerTime} segments={show.info.segments} />}
        <div className="overlay top">
          <Seg label="Sudut pandang" value={view} onChange={setView} options={[['audience', 'Penonton'], ['angle', 'Miring'], ['side', 'Samping'], ['top', 'Atas']]} />
        </div>
        <AiPill />
      </main>
      <aside className="right">
        <div className="tabs" role="tablist">
          {project && <button role="tab" aria-selected={panel === 'scene'} onClick={() => setPanel('scene')}>Babak</button>}
          {project && <button role="tab" aria-selected={panel === 'show'} onClick={() => setPanel('show')}>Pertunjukan</button>}
          <button role="tab" aria-selected={panel === 'safety'} onClick={() => setPanel('safety')}>Keselamatan{errors > 0 && <em>{errors}</em>}</button>
        </div>
        {panel === 'scene' && (scene ? <SceneInspector scene={scene} /> : <p className="empty">Pilih atau tambahkan babak di sebelah kiri.</p>)}
        {panel === 'show' && project && <ShowInspector project={project} />}
        {panel === 'safety' && show && (
          <div className="inspector">
            <Issues info={show.info} />
            {show.info.notes.length > 0 && (<><h3>Penyesuaian otomatis</h3><ul className="notes">{show.info.notes.map((n, i) => <li key={i}>{n}</li>)}</ul></>)}
            <Charts info={show.info} />
          </div>
        )}
        <div className="foot">
          <button className="primary" disabled={!show} onClick={() => void loadLive()}><Send size={15} />Muat ke Operator</button>
        </div>
      </aside>
      {show && <Timeline show={show} editable={!!project} />}
      {dialog && <Projects onClose={() => setDialog(false)} />}
    </div>
  );
}
