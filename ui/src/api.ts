import { Evaluator } from './engine';
import type { LiveStatus, Music, Project, ProjectItem, ShowData, ShowInfo } from './types';

/**
 * Static demo build (`VITE_STATIC=1`): a read-only viewer served from plain
 * files, with no Drone Studio server behind it. `scripts/build-demo.sh`
 * writes those files from the real server.
 */
export const STATIC = import.meta.env.VITE_STATIC === '1';

function staticPath(path: string, init?: RequestInit): string {
  const base = `${import.meta.env.BASE_URL}data/`;
  if (init?.method && init.method !== 'GET') throw new Error('Demo ini hanya-baca. Unduh Drone Studio untuk merancang dan menerbangkan.');
  if (path === '/me') return `${base}me.json`;
  if (path === '/show') return `${base}show.json`;
  if (/^\/show\/\d+\/data$/.test(path)) return `${base}show.bin`;
  throw new Error('Tidak tersedia di demo');
}

async function call(path: string, init?: RequestInit): Promise<Response> {
  let r: Response;
  try {
    r = await fetch(STATIC ? staticPath(path, init) : `/api${path}`, init);
  } catch {
    throw new Error('Aplikasi tidak merespons. Pastikan Drone Studio masih berjalan.');
  }
  if (!r.ok) {
    const body = await r.text();
    let message = body;
    try {
      message = JSON.parse(body).error ?? body;
    } catch { /* bukan JSON */ }
    throw new Error(message || `Permintaan gagal (${r.status})`);
  }
  return r;
}
const json = (method: string, body: unknown): RequestInit => ({
  method,
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify(body),
});

export const api = {
  me: async (): Promise<{ operator: boolean }> => (await call('/me')).json(),
  projects: async (): Promise<ProjectItem[]> => (await call('/projects')).json(),
  open: async (id: string): Promise<{ project: Project; show: ShowInfo }> =>
    (await call(`/projects/${id}`, { method: 'POST' })).json(),
  project: async (id: string): Promise<Project> => (await call(`/projects/${id}`)).json(),
  save: async (p: Project): Promise<ShowInfo> => (await call(`/projects/${p.id}`, json('PUT', p))).json(),
  remove: async (id: string) => void (await call(`/projects/${id}`, { method: 'DELETE' })),
  show: async (): Promise<ShowInfo> => (await call('/show')).json(),
  data: async (info: ShowInfo): Promise<ShowData> => {
    const buf = await (await call(`/show/${info.revision}/data`)).arrayBuffer();
    return { info, eval: await Evaluator.create(buf) };
  },
  importShow: async (f: File): Promise<ShowInfo> => (await call('/show', { method: 'POST', body: f })).json(),
  image: async (f: File, invert: boolean): Promise<number[][]> =>
    (await (await call(`/image?invert=${invert}`, { method: 'POST', body: f })).json()).points,
  music: async (f: File): Promise<Music> =>
    (await call(`/music?name=${encodeURIComponent(f.name)}`, { method: 'POST', body: f })).json(),
  live: async (body: Record<string, unknown>) => void (await call('/live', json('POST', body))),
  load: async () => void (await call('/live/load', { method: 'POST' })),
  aiStatus: async (): Promise<{ ready: boolean; model: string; reason: string | null }> => (await call('/ai')).json(),
  ai: async (body: { conversation: string | null; text: string; images: AiImage[] }): Promise<AiReply> =>
    (await call('/ai', json('POST', body))).json(),
};

export interface AiImage { mediaType: string; data: string; label: string }
export interface AiAction { tool: string; ok: boolean; safe: boolean | null; error: string | null }
export interface AiReply {
  conversation: string;
  reply: string;
  actions: AiAction[];
  changed: boolean;
  project?: Project;
  show?: ShowInfo;
}

export interface LiveFrame { clock: number; n: number; pos: Float32Array; col: Uint8Array; state: Uint8Array; battery: Uint8Array }
const STRIDE = 17;

export function connect(onStatus: (s: LiveStatus) => void, onFrame: (f: LiveFrame) => void, onLink: (up: boolean) => void) {
  if (STATIC) return () => undefined;
  let ws: WebSocket | undefined;
  let stopped = false;
  let timer = 0;
  const open = () => {
    ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/ws`);
    ws.binaryType = 'arraybuffer';
    ws.onopen = () => onLink(true);
    ws.onmessage = (e) => {
      if (typeof e.data === 'string') return onStatus(JSON.parse(e.data));
      const v = new DataView(e.data as ArrayBuffer);
      const n = (v.byteLength - 4) / STRIDE;
      const f: LiveFrame = {
        clock: v.getFloat32(0, true), n,
        pos: new Float32Array(n * 3), col: new Uint8Array(n * 3), state: new Uint8Array(n), battery: new Uint8Array(n),
      };
      for (let i = 0, o = 4; i < n; i++, o += STRIDE) {
        for (let k = 0; k < 3; k++) {
          f.pos[i * 3 + k] = v.getFloat32(o + k * 4, true);
          f.col[i * 3 + k] = v.getUint8(o + 12 + k);
        }
        f.state[i] = v.getUint8(o + 15);
        f.battery[i] = v.getUint8(o + 16);
      }
      onFrame(f);
    };
    ws.onclose = () => {
      onLink(false);
      if (!stopped) timer = window.setTimeout(open, 1000);
    };
  };
  open();
  return () => {
    stopped = true;
    clearTimeout(timer);
    ws?.close();
  };
}
