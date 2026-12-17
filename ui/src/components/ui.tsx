import { useEffect, useId, useRef, useState, type ReactNode } from 'react';

export function Field({ label, hint, children, id }: { label: string; hint?: ReactNode; children: ReactNode; id?: string }) {
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <div className="control">{children}</div>
      {hint && <p className="hint">{hint}</p>}
    </div>
  );
}

/** Angka dengan pengetikan bebas; nilai baru dikirim bila sah. */
export function Num(p: {
  label: string; value: number; min: number; max: number; step?: number; unit?: string; hint?: ReactNode;
  slider?: boolean; digits?: number; onChange: (v: number) => void;
}) {
  const id = useId();
  const step = p.step ?? 1;
  const show = (v: number) => String(Number(v.toFixed(p.digits ?? 2)));
  const [text, setText] = useState(show(p.value));
  const focus = useRef(false);
  useEffect(() => {
    if (!focus.current) setText(show(p.value));
  }, [p.value]);
  const commit = (raw: string) => {
    const v = Number(raw.replace(',', '.'));
    if (raw.trim() !== '' && Number.isFinite(v)) p.onChange(Math.min(p.max, Math.max(p.min, v)));
  };
  return (
    <Field label={p.label} hint={p.hint} id={id}>
      {p.slider && (
        <input
          type="range" min={p.min} max={p.max} step={step} value={p.value} aria-label={`${p.label}, geser`}
          style={{ '--fill': `${((p.value - p.min) / (p.max - p.min)) * 100}%` } as React.CSSProperties}
          onChange={(e) => p.onChange(Number(e.target.value))}
        />
      )}
      <span className="num">
        <input
          id={id} inputMode="decimal" value={text}
          onFocus={(e) => { focus.current = true; e.target.select(); }}
          onChange={(e) => { setText(e.target.value); }}
          onBlur={() => { focus.current = false; commit(text); setText(show(p.value)); }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') commit(text);
            if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
              e.preventDefault();
              const v = Math.min(p.max, Math.max(p.min, p.value + (e.key === 'ArrowUp' ? step : -step)));
              p.onChange(v);
              setText(show(v));
            }
          }}
        />
        {p.unit && <span className="unit">{p.unit}</span>}
      </span>
    </Field>
  );
}

export function Select<T extends string>(p: { label: string; value: T; options: [T, string][]; onChange: (v: T) => void; hint?: ReactNode }) {
  const id = useId();
  return (
    <Field label={p.label} hint={p.hint} id={id}>
      <select id={id} value={p.value} onChange={(e) => p.onChange(e.target.value as T)}>
        {p.options.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
      </select>
    </Field>
  );
}

export function Text(p: { label: string; value: string; max?: number; hint?: ReactNode; onChange: (v: string) => void }) {
  const id = useId();
  return (
    <Field label={p.label} hint={p.hint} id={id}>
      <input id={id} type="text" value={p.value} maxLength={p.max ?? 80} onChange={(e) => p.onChange(e.target.value)} />
    </Field>
  );
}

export function Color(p: { label: string; value: string; onChange: (v: string) => void }) {
  const id = useId();
  return (
    <Field label={p.label} id={id}>
      <input id={id} type="color" value={p.value} onChange={(e) => p.onChange(e.target.value)} />
      <span className="unit">{p.value}</span>
    </Field>
  );
}

export function Check(p: { label: string; value: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <label className="check">
      <input type="checkbox" checked={p.value} disabled={p.disabled} onChange={(e) => p.onChange(e.target.checked)} />
      <span>{p.label}</span>
    </label>
  );
}

export function Seg<T extends string>(p: { label: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <div className="seg" role="radiogroup" aria-label={p.label}>
      {p.options.map(([v, l]) => (
        <button key={v} role="radio" aria-checked={v === p.value} onClick={() => p.onChange(v)}>{l}</button>
      ))}
    </div>
  );
}

/** Tombol tekan-tahan untuk tindakan yang tidak bisa dibatalkan. */
export function HoldButton(p: { label: string; ms: number; disabled?: boolean; className?: string; onDone: () => void }) {
  const [on, setOn] = useState(false);
  const timer = useRef(0);
  const start = () => {
    if (p.disabled || on) return;
    setOn(true);
    timer.current = window.setTimeout(() => { setOn(false); p.onDone(); }, p.ms);
  };
  const stop = () => { clearTimeout(timer.current); setOn(false); };
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <button
      className={`press ${p.className ?? ''}`} data-on={on} disabled={p.disabled}
      style={{ '--ms': `${p.ms}ms` } as React.CSSProperties}
      onPointerDown={start} onPointerUp={stop} onPointerLeave={stop} onPointerCancel={stop}
      onKeyDown={(e) => { if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) { e.preventDefault(); start(); } }}
      onKeyUp={stop} onBlur={stop}
    >
      <span>{on ? 'Tahan terus' : p.label}</span>
    </button>
  );
}

export function Dialog(p: { title: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { ref.current?.showModal(); }, []);
  return (
    <dialog
      ref={ref} aria-label={p.title} onClose={p.onClose}
      onClick={(e) => { if (e.target === ref.current) ref.current?.close(); }}
    >
      <div className="dialog">
        <h2>{p.title}</h2>
        {p.children}
      </div>
    </dialog>
  );
}
