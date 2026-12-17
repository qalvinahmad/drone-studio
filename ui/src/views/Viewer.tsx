import { Maximize, PanelRight, X } from 'lucide-react';
import { useMemo, useState } from 'react';
import { Charts, Issues } from '../components/Charts';
import { Sky, liveFeed, showFeed, type View } from '../components/Sky';
import { Timeline } from '../components/Timeline';
import { Seg } from '../components/ui';
import { clock } from '../player';
import { useApp } from '../store';
import { STATIC } from '../api';

const NONE = new Set<number>();

export function Viewer() {
  const { show, live, operator } = useApp();
  const [view, setView] = useState<View>('audience');
  const [side, setSide] = useState(false);
  const [source, setSource] = useState<'design' | 'live'>(operator || STATIC ? 'design' : 'live');
  const n = live?.units.length ?? 0;
  const feed = useMemo(
    () => (source === 'live' ? (n ? liveFeed(n, false, NONE) : null) : show ? showFeed(show, false) : null),
    [source, show, n],
  );
  const info = show?.info;
  return (
    <div className="viewer" data-side={side}>
      <main>
        <Sky
          feed={feed} view={view} bodies={false} label="Tampilan penonton" radius={info?.venue.radius ?? 150} ceiling={null}
          height={info?.report.maxAltitude ?? live?.show?.maxAltitude ?? 60} reach={info?.report.maxRadius ?? 60}
        />
        <div className="overlay top">
          <Seg label="Sudut pandang" value={view} onChange={setView} options={[['audience', 'Penonton'], ['angle', 'Miring'], ['side', 'Samping'], ['top', 'Atas']]} />
          {!STATIC && <Seg label="Sumber" value={source} onChange={setSource} options={[['design', 'Rancangan'], ['live', 'Langsung']]} />}
          <button className="icon solid" aria-label="Layar penuh" title="Layar penuh" onClick={() => void document.querySelector('.viewer main')?.requestFullscreen?.().catch(() => undefined)}><Maximize size={16} /></button>
          {info && source === 'design' && <button className="icon solid" aria-label="Validasi" title="Validasi" aria-pressed={side} onClick={() => setSide(!side)}><PanelRight size={16} /></button>}
        </div>
        {source === 'live' && (
          <div className="overlay bottom">
            <p className="caption">{!live?.show ? 'Operator belum memuat pertunjukan' : live.phase === 'running' || live.phase === 'returning' ? `${live.show.name}, ${clock(live.clock)}` : `${live.show.name}, armada di darat`}</p>
          </div>
        )}
      </main>
      {side && info && source === 'design' && (
        <aside className="right">
          <div className="tabs"><h2>Validasi</h2><span className="spacer" /><button className="icon" aria-label="Tutup" onClick={() => setSide(false)}><X size={16} /></button></div>
          <div className="inspector"><Issues info={info} /><Charts info={info} /></div>
        </aside>
      )}
      {show && source === 'design' && <Timeline show={show} editable={false} />}
    </div>
  );
}
