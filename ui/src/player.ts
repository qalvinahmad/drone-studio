/**
 * Jam pemutaran di luar React: kanvas membacanya 60 kali per detik tanpa
 * memicu render ulang. Bila ada musik, jam mengikuti audio.
 */
import { useSyncExternalStore } from 'react';

class Player {
  t = 0;
  playing = false;
  duration = 1;
  speed = 1;
  readonly audio = new Audio();
  private hasAudio = false;
  private last = 0;
  private subs = new Set<() => void>();
  private shown = 0;

  constructor() {
    this.audio.preload = 'auto';
    const loop = (now: number) => {
      const dt = Math.min((now - this.last) / 1000, 0.25);
      this.last = now;
      if (this.playing) {
        // Audio bisa lebih pendek dari pertunjukan; setelah habis, jam jalan sendiri.
        const follow = this.hasAudio && !this.audio.paused && !this.audio.ended && this.audio.readyState >= 2;
        this.t = follow ? this.audio.currentTime : this.t + dt * this.speed;
        if (this.t >= this.duration) {
          this.t = this.duration;
          this.pause();
        }
        if (now - this.shown > 80) {
          this.shown = now;
          this.emit();
        }
      }
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
  }

  private emit() {
    this.subs.forEach((f) => f());
  }
  subscribe = (f: () => void) => {
    this.subs.add(f);
    return () => void this.subs.delete(f);
  };

  setDuration(d: number) {
    this.duration = d;
    if (this.t > d) this.seek(d);
    this.emit();
  }
  setMusic(file: string | null) {
    const src = file ? `/api/music/${file}` : '';
    if (this.audio.getAttribute('src') === src || (!src && !this.hasAudio)) return;
    this.audio.pause();
    this.hasAudio = !!src;
    if (src) this.audio.setAttribute('src', src);
    else this.audio.removeAttribute('src');
    this.audio.load();
    if (this.playing) this.play();
  }
  play() {
    if (this.t >= this.duration - 0.05) this.t = 0;
    this.playing = true;
    if (this.hasAudio) {
      this.audio.playbackRate = this.speed;
      this.audio.currentTime = this.t;
      this.audio.play().catch(() => undefined);
    }
    this.emit();
  }
  pause() {
    this.playing = false;
    this.audio.pause();
    this.emit();
  }
  toggle = () => (this.playing ? this.pause() : this.play());
  seek(t: number) {
    this.t = Math.max(0, Math.min(this.duration, t));
    if (this.hasAudio) {
      this.audio.currentTime = this.t;
      if (this.playing && this.audio.paused) this.audio.play().catch(() => undefined);
    }
    this.emit();
  }
  setSpeed(v: number) {
    this.speed = v;
    this.audio.playbackRate = v;
    this.emit();
  }
}

export const player = new Player();
export const useTime = () => useSyncExternalStore(player.subscribe, () => player.t);
export const usePlaying = () => useSyncExternalStore(player.subscribe, () => player.playing);
export const useSpeed = () => useSyncExternalStore(player.subscribe, () => player.speed);

export function clock(t: number) {
  const s = Math.max(0, t);
  return `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
}
