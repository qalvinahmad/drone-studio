export type Vec3 = [number, number, number];

export type Shape =
  | { type: 'grid' | 'ring' | 'disc' | 'sphere' | 'cube' | 'helix' | 'wave' }
  | { type: 'heart' | 'star'; fill: boolean }
  | { type: 'text'; value: string }
  | { type: 'image'; points: number[][] };
export type MotionKind = 'still' | 'spin' | 'wave' | 'breathe' | 'drift';
export type LightKind =
  | 'solid' | 'vertical' | 'horizontal' | 'radial' | 'rainbow' | 'twinkle' | 'pulse' | 'chase' | 'image';

export interface Scene {
  id: string;
  name: string;
  shape: Shape;
  size: number | null;
  altitude: number;
  x: number;
  y: number;
  yaw: number;
  tilt: number;
  hold: number;
  transition: number | null;
  swirl: number;
  blackout: boolean;
  motion: { kind: MotionKind; amount: number; cycles: number };
  light: { kind: LightKind; a: string; b: string; speed: number };
}

export interface Limits {
  minDistance: number;
  maxAltitude: number;
  minAltitude: number;
  maxSpeedXy: number;
  maxSpeedUp: number;
  maxSpeedDown: number;
  maxAcceleration: number;
  maxFlightTime: number;
}
export interface Venue { name: string; lat: number; lon: number; heading: number; radius: number }
export interface Music { file: string; name: string }

export interface Project {
  id: string;
  name: string;
  drones: number;
  pad: { spacing: number; columns: number; takeoffAltitude: number };
  limits: Limits;
  venue: Venue;
  beat: { bpm: number; offset: number; snap: 'off' | 'beat' | 'bar' };
  music: Music | null;
  scenes: Scene[];
}
export interface ProjectItem { id: string; name: string; drones: number; scenes: number }

export interface Segment {
  kind: 'takeoff' | 'transition' | 'hold' | 'return' | 'landing' | 'show';
  name: string;
  start: number;
  end: number;
  scene: number | null;
}
export interface Issue {
  kind: string;
  severity: 'error' | 'warning';
  message: string;
  start: number;
  end: number;
  at: number;
  worst: number;
  limit: number;
  drones: number[];
}
export interface Report {
  safe: boolean;
  issues: Issue[];
  series: {
    t: number[];
    distance: (number | null)[];
    altitude: number[];
    speedXy: number[];
    speedZ: number[];
    acceleration: number[];
  };
  minDistance: number | null;
  maxAltitude: number;
  maxSpeedXy: number;
  maxSpeedZ: number;
  maxAcceleration: number;
  /** m/s³; ArduCopter needs PSC_*_JERK at least this high. */
  maxJerk: number;
  maxRadius: number;
}
export interface ShowInfo {
  revision: number;
  project: string | null;
  name: string;
  n: number;
  rate: number;
  frames: number;
  duration: number;
  segments: Segment[];
  notes: string[];
  limits: Limits;
  venue: Venue;
  music: Music | null;
  report: Report;
}
export interface ShowData { info: ShowInfo; eval: import('./engine').Evaluator }

export interface Stage { id: string; label: string; status: 'ok' | 'todo' | 'wait' | 'error'; detail: string }
export interface Unit {
  /** Index in the fleet (and in the binary frame). */
  i: number;
  id: string;
  slot: number | null;
  state: number;
  mode: string;
  armed: boolean;
  battery: number;
  fix: number;
  sats: number;
  alt: number;
  speed: number;
  deviation: number;
  problem: string | null;
}
export interface Alert { id: number; time: number; showTime: number; level: 'info' | 'warning' | 'critical'; text: string }
export interface LiveStatus {
  phase: 'standby' | 'countdown' | 'running' | 'returning' | 'finished';
  clock: number;
  rate: number;
  countdown: number;
  holding: boolean;
  returning: boolean;
  returnLeft: number | null;
  authorized: boolean;
  autoHold: boolean;
  wind: number;
  backend: 'sim' | 'mavlink';
  bind: string | null;
  stages: Stage[];
  checklist: { id: string; label: string; ok: boolean }[];
  closest: number | null;
  show: {
    name: string; n: number; duration: number; revision: number; segments: Segment[];
    minDistance: number; radius: number; maxAltitude: number;
  } | null;
  /** For big fleets `units` lists only drones that need attention. */
  units: Unit[];
  partial: boolean;
  fleet: { n: number; air: number; states: number[]; battery: { min: number; avg: number; hist: number[] } };
  exec: 'sim' | 'stream' | 'onboard';
  alerts: Alert[];
}
