import { create } from 'zustand';
import { api, type AiAction, type AiImage } from './api';
import { adoptRemote, flush, remote } from './store';

/** Isi keranjang: satu gambar, atau satu video yang sudah dipotong jadi bingkai. */
export interface Item {
  id: number;
  kind: 'image' | 'video';
  name: string;
  preview: string;
  frames: AiImage[];
}

export interface Turn {
  ask: string;
  files: number;
  started: number;
  reply?: string;
  actions?: AiAction[];
  error?: string;
}

interface AiState {
  ready: boolean | null;
  reason: string | null;
  conversation: string | null;
  turns: Turn[];
  busy: boolean;
  preparing: number;
  basket: Item[];
}

export const useAi = create<AiState>(() => ({
  ready: null, reason: null, conversation: null, turns: [], busy: false, preparing: 0, basket: [],
}));
const { setState: set, getState: get } = useAi;

export async function checkAi() {
  try {
    const s = await api.aiStatus();
    set({ ready: s.ready, reason: s.reason });
  } catch {
    set({ ready: false, reason: 'Server tidak menjawab' });
  }
}

const MAX_SIDE = 1568;
const VIDEO_FRAMES = 6;
const MAX_FRAMES = 20;

const toBase64 = (b: Blob) =>
  new Promise<string>((ok, fail) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result).split(',')[1] ?? '');
    r.onerror = () => fail(r.error);
    r.readAsDataURL(b);
  });

const blob = (c: HTMLCanvasElement, type: string) =>
  new Promise<Blob>((ok, fail) => c.toBlob((b) => (b ? ok(b) : fail(new Error('Gambar gagal diproses'))), type, 0.86));

/** Perkecil agar muat batas API; PNG dipertahankan supaya transparansi logo tidak hilang. */
async function encode(src: CanvasImageSource, w: number, h: number, png: boolean, label: string): Promise<AiImage> {
  const k = Math.min(1, MAX_SIDE / Math.max(w, h));
  const c = document.createElement('canvas');
  c.width = Math.max(1, Math.round(w * k));
  c.height = Math.max(1, Math.round(h * k));
  c.getContext('2d')!.drawImage(src, 0, 0, c.width, c.height);
  let b = await blob(c, png ? 'image/png' : 'image/jpeg');
  if (b.size > 4.5e6) b = await blob(c, 'image/jpeg');
  return { mediaType: b.type, data: await toBase64(b), label };
}

async function fromImage(f: File): Promise<AiImage[]> {
  const bmp = await createImageBitmap(f);
  try {
    return [await encode(bmp, bmp.width, bmp.height, f.type === 'image/png' || f.type === 'image/webp', f.name)];
  } finally {
    bmp.close();
  }
}

/** Bingkai tersebar merata; Claude membaca gambar, bukan video. */
async function fromVideo(f: File, url: string): Promise<AiImage[]> {
  const v = document.createElement('video');
  v.muted = true;
  v.preload = 'auto';
  v.src = url;
  await new Promise<void>((ok, fail) => {
    v.onloadeddata = () => ok();
    v.onerror = () => fail(new Error(`Video ${f.name} tidak bisa dibaca peramban ini`));
  });
  const out: AiImage[] = [];
  const d = Number.isFinite(v.duration) ? v.duration : 0;
  for (let i = 0; i < VIDEO_FRAMES; i++) {
    const t = (d * (i + 0.5)) / VIDEO_FRAMES;
    await new Promise<void>((ok) => {
      v.onseeked = () => ok();
      v.currentTime = t;
    });
    out.push(await encode(v, v.videoWidth, v.videoHeight, false, `${f.name}, bingkai ${i + 1}/${VIDEO_FRAMES} pada ${t.toFixed(1)} dtk`));
  }
  return out;
}

const note = (name: string, error: string) =>
  set((s) => ({ turns: [...s.turns, { ask: name, files: 0, started: Date.now(), error }] }));

let itemId = 1;
export async function addFiles(files: Iterable<File>) {
  for (const f of files) {
    const kind = f.type.startsWith('video/') ? 'video' : f.type.startsWith('image/') ? 'image' : null;
    if (!kind) {
      note(f.name, 'Keranjang hanya menerima gambar dan video.');
      continue;
    }
    const used = get().basket.reduce((n, i) => n + i.frames.length, 0);
    if (used + (kind === 'video' ? VIDEO_FRAMES : 1) > MAX_FRAMES) {
      note(f.name, `Keranjang penuh: paling banyak ${MAX_FRAMES} gambar atau bingkai video sekali kirim.`);
      break;
    }
    const preview = URL.createObjectURL(f);
    set((s) => ({ preparing: s.preparing + 1 }));
    try {
      const frames = kind === 'video' ? await fromVideo(f, preview) : await fromImage(f);
      set((s) => ({ basket: [...s.basket, { id: itemId++, kind, name: f.name, preview, frames }] }));
    } catch (e) {
      URL.revokeObjectURL(preview);
      note(f.name, e instanceof Error ? e.message : String(e));
    } finally {
      set((s) => ({ preparing: s.preparing - 1 }));
    }
  }
}

export function removeItem(id: number) {
  const it = get().basket.find((i) => i.id === id);
  if (it) URL.revokeObjectURL(it.preview);
  set((s) => ({ basket: s.basket.filter((i) => i.id !== id) }));
}

export function newChat() {
  for (const i of get().basket) URL.revokeObjectURL(i.preview);
  set({ conversation: null, turns: [], basket: [] });
}

export async function ask(text: string) {
  const s = get();
  if (s.busy || s.preparing > 0 || (!text.trim() && s.basket.length === 0)) return;
  const images = s.basket.flatMap((i) => i.frames);
  const turn: Turn = { ask: text.trim(), files: s.basket.length, started: Date.now() };
  for (const i of s.basket) URL.revokeObjectURL(i.preview);
  set({ busy: true, basket: [], turns: [...s.turns, turn] });
  const finish = (patch: Partial<Turn>) =>
    set((st) => ({ turns: st.turns.map((t) => (t === turn ? { ...t, ...patch } : t)) }));
  remote.paused = true;
  try {
    // AI harus melihat suntingan terbaru, bukan versi sebelum debounce.
    await flush();
    const r = await api.ai({ conversation: get().conversation, text: turn.ask, images });
    set({ conversation: r.conversation });
    finish({ reply: r.reply, actions: r.actions });
    if (r.changed && r.show) await adoptRemote(r.project ?? null, r.show);
  } catch (e) {
    finish({ error: e instanceof Error ? e.message : String(e) });
  } finally {
    remote.paused = false;
    set({ busy: false });
  }
}
