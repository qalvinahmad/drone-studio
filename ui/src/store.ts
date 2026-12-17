import { create } from 'zustand';
import { STATIC, api, type LiveFrame } from './api';
import { player } from './player';
import type { LiveStatus, Project, ProjectItem, Scene, ShowData, ShowInfo } from './types';

export type Tab = 'studio' | 'operator' | 'viewer';
export interface Toast { id: number; text: string; bad: boolean }

interface State {
  tab: Tab;
  operator: boolean | null;
  projects: ProjectItem[];
  project: Project | null;
  show: ShowData | null;
  saving: 'saved' | 'pending' | 'failed';
  saveError: string | null;
  scene: string | null;
  past: Project[];
  future: Project[];
  live: LiveStatus | null;
  linked: boolean;
  toasts: Toast[];
}

export const useApp = create<State>(() => ({
  tab: 'studio', operator: null, projects: [], project: null, show: null, saving: 'saved', saveError: null,
  scene: null, past: [], future: [], live: null, linked: false, toasts: [],
}));
const { setState: set, getState: get } = useApp;

/** Bingkai langsung terakhir; dibaca kanvas, sengaja di luar React. */
export const liveFrame: { current: LiveFrame | null } = { current: null };

let toastId = 1;
export function toast(text: string, bad = false) {
  const id = toastId++;
  set((s) => ({ toasts: [...s.toasts.slice(-2), { id, text, bad }] }));
  setTimeout(() => dismiss(id), bad ? 8000 : 3500);
}
export const dismiss = (id: number) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));

export async function attempt<T>(f: () => Promise<T>): Promise<T | undefined> {
  try {
    return await f();
  } catch (e) {
    toast(e instanceof Error ? e.message : String(e), true);
    return undefined;
  }
}

/** Babak yang harus ditampilkan begitu hasil kompilasinya tiba. */
let focus: string | null = null;

/** Posisi yang sama secara makna di versi baru: babak sama, bagian babak sama. */
function carry(old: ShowInfo, info: ShowInfo, t: number): number {
  const a = old.segments.find((s) => t <= s.end);
  const b = a && info.segments.find((s) => s.kind === a.kind && s.scene === a.scene);
  return a && b ? b.start + ((t - a.start) / Math.max(a.end - a.start, 1e-6)) * (b.end - b.start) : t;
}

async function adopt(info: ShowInfo) {
  const data = await api.data(info);
  const now = get().show;
  if (get().operator && now && now.info.revision > info.revision) return;
  const t = now && !player.playing ? carry(now.info, info, player.t) : player.t;
  player.setDuration(info.duration);
  player.setMusic(info.music?.file ?? null);
  set({ show: data });
  if (t !== player.t) player.seek(t);
  if (focus) {
    const id = focus;
    focus = null;
    selectScene(id);
  }
}

export async function boot() {
  const me = await api.me();
  if (!me.operator) {
    set({ operator: false, tab: 'viewer' });
    // Penonton mengikuti rancangan terbaru operator.
    const follow = async () => {
      try {
        const info = await api.show();
        if (info.revision !== get().show?.info.revision) await adopt(info);
        if (STATIC) return;
      } catch {
        // Belum ada pertunjukan, atau server sedang tidak terjangkau: coba lagi nanti.
      }
      setTimeout(() => void follow(), 4000);
    };
    void follow();
    return;
  }
  const projects = await api.projects();
  set({ operator: true, projects });
  if (projects[0]) await openProject(projects[0].id);
  void follow();
}

/** Hentikan sementara pengikut saat AI di aplikasi sedang bekerja. */
export const remote = { paused: false };

/**
 * Perubahan dari luar editor (klien MCP) diikuti dalam beberapa detik.
 * Suntingan sendiri yang belum tersimpan selalu menang.
 */
async function follow() {
  try {
    const s = get();
    if (!remote.paused && s.saving === 'saved' && !running) {
      const info = await api.show();
      if (info.revision > (get().show?.info.revision ?? 0) && get().saving === 'saved') {
        const project = info.project ? await api.project(info.project) : null;
        await adoptRemote(project, info);
      }
    }
  } catch {
    // Belum ada pertunjukan atau server sibuk menghitung: coba lagi nanti.
  }
  setTimeout(() => void follow(), 3000);
}

/**
 * Pakai versi yang dibuat AI atau klien MCP. Versi sebelumnya masuk riwayat
 * undo, jadi perubahan AI bisa diurungkan seperti suntingan biasa.
 */
export async function adoptRemote(project: Project | null, info: ShowInfo) {
  const s = get();
  if (project) {
    const before = s.project;
    const same = before?.id === project.id;
    const scene = project.scenes.some((x) => x.id === s.scene) ? s.scene : project.scenes[0]?.id ?? null;
    set({
      project, scene, saving: 'saved', saveError: null, future: [],
      past: same && before ? [...s.past.slice(-99), before] : [],
    });
    lastEdit = { key: '', at: 0 };
  } else {
    set({ project: null, scene: null, past: [], future: [] });
  }
  await adopt(info);
  set({ projects: await api.projects() });
}

export async function openProject(id: string) {
  await flush();
  const r = await api.open(id);
  player.pause();
  player.seek(0);
  set({
    project: r.project, scene: r.project.scenes[0]?.id ?? null, past: [], future: [], saving: 'saved', saveError: null,
  });
  await adopt(r.show);
}

let timer = 0;
let running: Promise<void> | null = null;

function schedule() {
  clearTimeout(timer);
  set({ saving: 'pending' });
  timer = window.setTimeout(() => void flush(), 300);
}

/** Simpan dan kompilasi versi terbaru. Suntingan selama proses dikirim sesudahnya. */
export async function flush(): Promise<void> {
  clearTimeout(timer);
  if (running) await running;
  if (get().saving !== 'pending') return;
  running = (async () => {
    const p = get().project;
    if (!p) return;
    try {
      const info = await api.save(p);
      const fresh = get().project === p;
      set({ saveError: null, ...(fresh ? { saving: 'saved' as const } : {}) });
      if (fresh) {
        await adopt(info);
        set({ projects: await api.projects() });
      }
    } catch (e) {
      if (get().project === p) set({ saving: 'failed', saveError: e instanceof Error ? e.message : String(e) });
    }
  })();
  await running;
  running = null;
  if (get().saving === 'pending') schedule();
}

let lastEdit = { key: '', at: 0 };
/** `key` menyatukan suntingan beruntun (misalnya geser slider) jadi satu langkah undo. */
export function edit(change: (p: Project) => Project, key = '') {
  const p = get().project;
  if (!p) return;
  const next = change(p);
  if (next === p) return;
  const merge = key !== '' && key === lastEdit.key && Date.now() - lastEdit.at < 900;
  lastEdit = { key, at: Date.now() };
  set((s) => ({ project: next, future: [], past: merge ? s.past : [...s.past.slice(-99), p] }));
  schedule();
}
function travel(from: 'past' | 'future', to: 'past' | 'future') {
  const s = get();
  const p = s[from][s[from].length - 1];
  if (!p || !s.project) return;
  const cur = s.project;
  set({ project: p, [from]: s[from].slice(0, -1), [to]: [...s[to], cur] } as Partial<State>);
  if (!p.scenes.some((x) => x.id === s.scene)) set({ scene: p.scenes[0]?.id ?? null });
  lastEdit = { key: '', at: 0 };
  schedule();
}
export const undo = () => travel('past', 'future');
export const redo = () => travel('future', 'past');

export function editScene(id: string, patch: Partial<Scene>, key = '') {
  edit((p) => ({ ...p, scenes: p.scenes.map((s) => (s.id === id ? { ...s, ...patch } : s)) }), key && `${id}:${key}`);
}

export const uid = () => Math.random().toString(36).slice(2, 10) + Date.now().toString(36);

export function addScene(copy?: Scene) {
  const scene: Scene = copy
    ? { ...structuredClone(copy), id: uid(), name: `${copy.name} (salinan)` }
    : {
        id: uid(), name: 'Babak baru', shape: { type: 'ring' }, size: null, altitude: 55, x: 0, y: 0, yaw: 0, tilt: 0,
        hold: 8, transition: null, swirl: 0, blackout: false, motion: { kind: 'still', amount: 1, cycles: 1 },
        light: { kind: 'solid', a: '#ffffff', b: '#3b7bff', speed: 0.3 },
      };
  edit((p) => {
    const i = copy ? p.scenes.findIndex((s) => s.id === copy.id) + 1 : p.scenes.length;
    return { ...p, scenes: [...p.scenes.slice(0, i), scene, ...p.scenes.slice(i)] };
  });
  set({ scene: scene.id });
  focus = scene.id;
}
export function removeScene(id: string) {
  edit((p) => {
    const i = p.scenes.findIndex((s) => s.id === id);
    const scenes = p.scenes.filter((s) => s.id !== id);
    if (get().scene === id) set({ scene: scenes[Math.min(i, scenes.length - 1)]?.id ?? null });
    return { ...p, scenes };
  });
}
export function moveScene(id: string, to: number) {
  edit((p) => {
    const i = p.scenes.findIndex((s) => s.id === id);
    if (i < 0 || to < 0 || to >= p.scenes.length || i === to) return p;
    const scenes = [...p.scenes];
    const [s] = scenes.splice(i, 1);
    scenes.splice(to, 0, s);
    return { ...p, scenes };
  });
}

/** Pilih babak dan pindahkan jam ke saat formasinya terbentuk. */
export function selectScene(id: string, seek = true) {
  set({ scene: id });
  const { project, show } = get();
  const i = project?.scenes.findIndex((s) => s.id === id) ?? -1;
  const segs = show?.info.segments.filter((s) => s.scene === i) ?? [];
  const seg = segs.find((s) => s.kind === 'hold') ?? segs[0];
  if (seek && seg && !player.playing) player.seek(seg.kind === 'hold' ? seg.start + 0.01 : seg.end);
}

export async function newProject() {
  const id = uid();
  const base = get().project;
  const p: Project = {
    id, name: 'Pertunjukan baru', drones: base?.drones ?? 100,
    pad: base?.pad ?? { spacing: 4.5, columns: 0, takeoffAltitude: 12 },
    limits: base?.limits ?? {
      minDistance: 3, maxAltitude: 120, minAltitude: 5, maxSpeedXy: 8, maxSpeedUp: 3, maxSpeedDown: 2.5,
      maxAcceleration: 4, maxFlightTime: 720,
    },
    // Lokasi sengaja tidak disalin: salah lokasi berbahaya.
    venue: { name: '', lat: 0, lon: 0, heading: 0, radius: 150 },
    beat: { bpm: 0, offset: 0, snap: 'off' }, music: null, scenes: [],
  };
  await flush();
  await api.save(p);
  set({ projects: await api.projects() });
  await openProject(id);
}

export async function deleteProject(id: string) {
  await flush();
  await api.remove(id);
  const projects = await api.projects();
  set({ projects });
  if (get().project?.id === id) {
    if (projects[0]) await openProject(projects[0].id);
    else await newProject();
  }
}

export async function importShow(f: File) {
  await flush();
  const info = await api.importShow(f);
  player.pause();
  player.seek(0);
  set({ project: null, scene: null });
  await adopt(info);
  toast(`"${info.name}" dibuka, ${info.n} drone`);
}

export const command = (body: Record<string, unknown>) => attempt(() => api.live(body));
export const loadLive = () =>
  attempt(async () => {
    while (get().saving === 'pending') await flush();
    if (get().saving === 'failed') throw new Error(`Rancangan terbaru belum tersimpan: ${get().saveError}`);
    await api.load();
    set({ tab: 'operator' });
  });
