import { ArrowUp, Film, ImagePlus, Paperclip, RotateCcw, Sparkles, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { addFiles, ask, checkAi, newChat, removeItem, useAi, type Turn } from '../ai';

const TOOL: Record<string, string> = {
  list_projects: 'Melihat daftar proyek',
  get_project: 'Membaca proyek',
  get_show: 'Memeriksa pertunjukan',
  open_project: 'Membuka proyek',
  create_project: 'Membuat proyek',
  update_settings: 'Mengubah pengaturan',
  add_scene: 'Menambah babak',
  update_scene: 'Mengubah babak',
  remove_scene: 'Menghapus babak',
  move_scene: 'Memindah babak',
  scene_from_image: 'Babak dari gambar',
  get_live_status: 'Membaca status armada',
};

function Elapsed({ since }: { since: number }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, []);
  return <>{Math.floor((Date.now() - since) / 1000)} dtk</>;
}

function Entry({ t, last, busy }: { t: Turn; last: boolean; busy: boolean }) {
  const pending = last && busy && t.reply === undefined && !t.error;
  return (
    <li>
      {(t.ask || t.files > 0) && (
        <p className="ai-ask">{t.ask}{t.files > 0 && <small>{t.ask && ', '}{t.files} lampiran</small>}</p>
      )}
      {t.actions && t.actions.length > 0 && (
        <ul className="ai-steps">
          {t.actions.map((a, i) => (
            <li key={i} data-state={!a.ok ? 'bad' : a.safe === false ? 'warn' : a.safe ? 'good' : 'plain'} title={a.error ?? undefined}>
              {TOOL[a.tool] ?? a.tool}
              {!a.ok ? <em>gagal</em> : a.safe === false ? <em>belum aman</em> : a.safe ? <em>aman</em> : null}
            </li>
          ))}
        </ul>
      )}
      {pending && <p className="ai-wait"><i />Mengerjakan, <Elapsed since={t.started} /></p>}
      {t.reply && <p className="ai-reply">{t.reply}</p>}
      {t.error && <p className="ai-error" role="alert">{t.error}</p>}
    </li>
  );
}

/**
 * Pil AI di bawah tengah. Saat disentuh kursor atau difokus, pil melebar dan
 * berubah jadi keranjang: taruh gambar atau video, tulis permintaan, kirim.
 */
export function AiPill() {
  const { ready, reason, turns, busy, preparing, basket } = useAi();
  const [text, setText] = useState('');
  const [drag, setDrag] = useState(0);
  const [log, setLog] = useState(true);
  const [near, setNear] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const list = useRef<HTMLOListElement>(null);

  useEffect(() => {
    if (ready === null) void checkAi();
  }, [ready]);
  useEffect(() => {
    setLog(true);
    list.current?.lastElementChild?.scrollIntoView({ block: 'end' });
  }, [turns]);
  useEffect(() => {
    const a = area.current;
    if (!a) return;
    a.style.height = '';
    if (text) a.style.height = `${Math.min(a.scrollHeight, 132)}px`;
  }, [text]);

  const send = () => {
    if (!ready || busy || preparing > 0 || (!text.trim() && basket.length === 0)) return;
    void ask(text);
    setText('');
  };
  const files = (e: React.DragEvent) => e.dataTransfer.types.includes('Files');
  const pinned = text !== '' || basket.length > 0 || drag > 0 || busy || preparing > 0;
  const canSend = !!ready && !busy && preparing === 0 && (text.trim() !== '' || basket.length > 0);

  return (
    <div
      className="ai"
      data-open={pinned}
      data-drag={drag > 0}
      onMouseEnter={() => setNear(true)}
      onMouseLeave={() => setNear(false)}
      onFocus={() => setNear(true)}
      onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setNear(false); }}
      onDragEnter={(e) => { if (files(e)) { e.preventDefault(); setDrag((n) => n + 1); } }}
      onDragOver={(e) => { if (files(e)) e.preventDefault(); }}
      onDragLeave={(e) => { if (files(e)) setDrag((n) => Math.max(0, n - 1)); }}
      onDrop={(e) => {
        if (!files(e)) return;
        e.preventDefault();
        setDrag(0);
        void addFiles(e.dataTransfer.files);
      }}
    >
      {turns.length > 0 && log && (
        <section className="ai-log" aria-label="Percakapan AI">
          <header>
            <h2>Asisten desain</h2>
            <button className="quiet" disabled={busy} onClick={newChat}><RotateCcw size={13} />Percakapan baru</button>
            <button className="icon" aria-label="Sembunyikan percakapan" onClick={() => setLog(false)}><X size={14} /></button>
          </header>
          <ol ref={list} aria-live="polite">
            {turns.slice(-6).map((t, i, a) => <Entry key={t.started + i} t={t} last={i === a.length - 1} busy={busy} />)}
          </ol>
        </section>
      )}
      <form className="ai-pill" onSubmit={(e) => { e.preventDefault(); send(); }}>
        <div className="ai-drawer">
          <div className="ai-basket" data-empty={basket.length === 0}>
            {basket.map((it) => (
              <figure key={it.id} title={it.name}>
                {it.kind === 'video'
                  ? <video src={it.preview} muted />
                  : <img src={it.preview} alt="" />}
                {it.kind === 'video' && <figcaption><Film size={11} />{it.frames.length} bingkai</figcaption>}
                <button type="button" className="icon" aria-label={`Keluarkan ${it.name}`} onClick={() => removeItem(it.id)}><X size={12} /></button>
              </figure>
            ))}
            <button type="button" className="ai-drop" onClick={() => file.current?.click()}>
              <ImagePlus size={18} />
              <span>{preparing > 0 ? 'Menyiapkan lampiran…' : basket.length ? 'Tambah' : 'Taruh gambar atau video di sini'}</span>
            </button>
          </div>
          <p className="ai-note">
            {ready === false
              ? <>{reason} Asisten lain tetap bisa masuk lewat MCP di <code>{location.origin}/mcp</code>.</>
              : <>AI bisa menyunting rancangan, tidak bisa menerbangkan drone. MCP: <code>{location.origin}/mcp</code></>}
          </p>
        </div>
        <div className="ai-row">
          <Sparkles size={16} className="ai-mark" aria-hidden />
          <textarea
            ref={area} rows={1} value={text} aria-label="Permintaan untuk AI"
            placeholder={ready === false ? 'AI belum aktif' : busy ? 'Menunggu jawaban…' : near || pinned ? 'Minta AI merancang, atau taruh gambar dan video…' : 'Tanya AI'}
            onChange={(e) => setText(e.target.value)}
            onPaste={(e) => { if (e.clipboardData.files.length) { e.preventDefault(); void addFiles(e.clipboardData.files); } }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); send(); }
              if (e.key === 'Escape') (e.target as HTMLElement).blur();
            }}
          />
          {!log && turns.length > 0 && (
            <button type="button" className="icon ai-extra" aria-label="Tampilkan percakapan" onClick={() => setLog(true)}><Sparkles size={14} /></button>
          )}
          <button type="button" className="icon ai-extra" aria-label="Lampirkan gambar atau video" onClick={() => file.current?.click()}><Paperclip size={15} /></button>
          <button type="submit" className="ai-send" aria-label="Kirim" disabled={!canSend}><ArrowUp size={16} /></button>
        </div>
        <input
          ref={file} type="file" accept="image/png,image/jpeg,image/webp,image/gif,video/*" multiple hidden
          onChange={(e) => { if (e.target.files) void addFiles(e.target.files); e.target.value = ''; }}
        />
      </form>
    </div>
  );
}
