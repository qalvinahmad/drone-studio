/** Frames drawn per second by the 3D view, measured over half a second. */
import { useSyncExternalStore } from 'react';

let fps = 0;
let count = 0;
let since = performance.now();
const subs = new Set<() => void>();

export function frameDrawn() {
  count++;
  const now = performance.now();
  if (now - since >= 500) {
    fps = Math.round((count * 1000) / (now - since));
    count = 0;
    since = now;
    subs.forEach((f) => f());
  }
}

export const useFps = () =>
  useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => void subs.delete(f);
    },
    () => fps,
  );
