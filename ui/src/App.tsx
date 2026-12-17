import { CircleAlert, ShieldCheck, ShieldX, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { STATIC, connect } from './api';
import { player } from './player';
import { boot, dismiss, flush, liveFrame, redo, toast, undo, useApp, type Tab } from './store';
import { Operator } from './views/Operator';
import { Studio } from './views/Studio';
import { Viewer } from './views/Viewer';

const TABS: [Tab, string][] = [['studio', 'Studio'], ['operator', 'Operator'], ['viewer', 'Viewer']];

export function App() {
  const { tab, operator, project, show, saving, saveError, toasts, live } = useApp();
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    boot().catch((e: Error) => setFailed(e.message));
    return connect(
      (live) => useApp.setState({ live }),
      (f) => { liveFrame.current = f; },
      (linked) => useApp.setState({ linked }),
    );
  }, []);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement;
      const typing = el.matches('input:not([type=range]):not([type=checkbox]), select, textarea');
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'z' && !typing && useApp.getState().tab === 'studio') {
        e.preventDefault();
        if (e.shiftKey) redo(); else undo();
      }
      if (e.key === ' ' && !typing && !el.matches('button, a, summary, input') && useApp.getState().tab !== 'operator') {
        e.preventDefault();
        player.toggle();
      }
    };
    const refuse = () => toast('Armada masih aktif. Daratkan semua drone sebelum menutup aplikasi.', true);
    window.addEventListener('keydown', key);
    window.addEventListener('ds-close-refused', refuse);
    return () => {
      window.removeEventListener('keydown', key);
      window.removeEventListener('ds-close-refused', refuse);
    };
  }, []);
  const go = (t: Tab) => {
    if (t === 'operator') player.pause();
    useApp.setState({ tab: t });
  };
  if (failed) return <div className="boot"><p>{failed}</p><button onClick={() => location.reload()}>Coba lagi</button></div>;
  if (operator === null) return <div className="boot"><p>Menyiapkan langit…</p></div>;
  const safe = show?.info.report.safe;
  const flying = live && live.phase !== 'standby' && live.phase !== 'finished';
  return (
    <div className="app">
      <header className="bar">
        <span className="brand">Drone Studio</span>
        {operator && (
          <nav>
            {TABS.map(([t, label]) => (
              <button key={t} aria-current={tab === t ? 'page' : undefined} onClick={() => go(t)}>
                {label}{t === 'operator' && flying && <i className="onair" title="Armada aktif" />}
              </button>
            ))}
          </nav>
        )}
        {STATIC && <span className="demo" title="Pertunjukan contoh. Merancang, AI, dan Operator ada di aplikasi desktop.">Demo hanya-baca</span>}
        <span className="spacer" />
        {show && <span className="title">{project?.name ?? show.info.name}<small>{show.info.n} drone</small></span>}
        {show && (
          <span className={`chip ${safe ? 'good' : 'bad'}`}>
            {safe ? <ShieldCheck size={15} /> : <ShieldX size={15} />}{safe ? 'Aman' : 'Belum aman'}
          </span>
        )}
        {operator && saving === 'failed'
          ? <button className="chip bad" title={saveError ?? ''} onClick={() => { useApp.setState({ saving: 'pending' }); void flush(); }}><CircleAlert size={15} />{saveError}</button>
          : operator && <span className="saved" aria-live="polite">{saving === 'pending' ? 'Menghitung…' : 'Tersimpan'}</span>}
      </header>
      {tab === 'studio' && <Studio />}
      {tab === 'operator' && <Operator />}
      {tab === 'viewer' && <Viewer />}
      <div className="toasts" role="status">
        {toasts.map((t) => (
          <div key={t.id} className={t.bad ? 'bad' : ''}>
            <span>{t.text}</span>
            <button className="icon" aria-label="Tutup pesan" onClick={() => dismiss(t.id)}><X size={14} /></button>
          </div>
        ))}
      </div>
    </div>
  );
}
