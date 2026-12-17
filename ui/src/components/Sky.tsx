import { Line, OrbitControls } from '@react-three/drei';
import { Canvas, useFrame, useThree } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import * as THREE from 'three';
import { liveFrame } from '../store';
import { player } from '../player';
import type { ShowData } from '../types';

export type View = 'audience' | 'angle' | 'top' | 'side';

/** Sumber posisi dan warna per bingkai. Warna 0..1, `mark` 1 untuk ditandai. */
interface Feed {
  n: number;
  read(pos: Float32Array, col: Float32Array, mark: Float32Array): void;
}

export function showFeed(d: ShowData, marks: boolean): Feed {
  const { n, rate, frames, report } = d.info;
  return {
    n,
    read(pos, col, mark) {
      const x = Math.max(0, Math.min(frames - 1, player.t * rate));
      const a = Math.floor(x);
      const b = Math.min(a + 1, frames - 1);
      const s = x - a;
      const ka = a * n * 3;
      const kb = b * n * 3;
      for (let i = 0; i < n * 3; i++) {
        pos[i] = d.pos[ka + i] + (d.pos[kb + i] - d.pos[ka + i]) * s;
        col[i] = (d.col[ka + i] + (d.col[kb + i] - d.col[ka + i]) * s) / 255;
      }
      mark.fill(0);
      if (marks) {
        for (const is of report.issues) {
          if (is.severity === 'error' && player.t >= is.start - 0.15 && player.t <= is.end + 0.15) {
            for (const k of is.drones) mark[k] = 1;
          }
        }
      }
    },
  };
}

export const STATE_COLORS: [number, number, number][] = [
  [0.5, 0.56, 0.78], // belum dimuat
  [0.35, 0.86, 0.66], // siap
  [0.45, 0.72, 1.0], // terbang
  [1.0, 0.72, 0.3], // mendarat
  [0.42, 0.48, 0.66], // mendarat selesai
  [1.0, 0.3, 0.34], // mati / jatuh
  [1.0, 0.3, 0.34], // tautan putus
  [0.86, 0.55, 1.0], // kendali manual
];

export function liveFeed(n: number, byState: boolean, selected: ReadonlySet<number>): Feed {
  let first = true;
  return {
    n,
    read(pos, col, mark) {
      const f = liveFrame.current;
      if (!f || f.n !== n) return;
      // Telemetri 15 Hz dihaluskan ke laju layar.
      const k = first ? 1 : 0.35;
      first = false;
      for (let i = 0; i < n * 3; i++) pos[i] += (f.pos[i] - pos[i]) * k;
      for (let i = 0; i < n; i++) {
        const c = STATE_COLORS[f.state[i]] ?? STATE_COLORS[0];
        for (let j = 0; j < 3; j++) col[i * 3 + j] = byState ? c[j] : f.col[i * 3 + j] / 255;
        mark[i] = selected.has(i) ? 1 : 0;
      }
    },
  };
}

const vertex = /* glsl */ `
  attribute vec3 tint;
  attribute float mark;
  uniform float uScale;
  varying vec3 vTint;
  varying float vMark;
  varying float vLit;
  void main() {
    // Warna lampu ditulis dalam sRGB, sedangkan pencampuran cahaya linear.
    vTint = pow(tint, vec3(2.2));
    vMark = mark;
    vLit = max(vTint.r, max(vTint.g, vTint.b));
    vec4 mv = modelViewMatrix * vec4(position, 1.0);
    gl_Position = projectionMatrix * mv;
    float px = uScale * 3.4 / max(-mv.z, 0.1);
    gl_PointSize = clamp(px, 6.0, 90.0) * (mark > 0.5 ? 1.5 : 1.0);
  }
`;
const fragment = /* glsl */ `
  uniform float uBody;
  varying vec3 vTint;
  varying float vMark;
  varying float vLit;
  void main() {
    float d = length(gl_PointCoord - 0.5) * 2.0;
    if (d > 1.0) discard;
    float s = vMark > 0.5 ? d * 1.5 : d;
    float core = smoothstep(0.30, 0.16, s);
    float halo = exp(-s * s * 7.0) * (1.0 - smoothstep(0.7, 1.0, s));
    vec3 hot = mix(vTint, vec3(vLit), 0.16);
    vec3 c = hot * core + vTint * halo * 0.6;
    c += vec3(0.10, 0.13, 0.26) * core * uBody * (1.0 - vLit);
    float ring = vMark * smoothstep(0.07, 0.03, abs(d - 0.86));
    c += vec3(1.0, 0.36, 0.38) * ring;
    gl_FragColor = vec4(c, 1.0);
    #include <colorspace_fragment>
  }
`;

function Drones({ feed, bodies }: { feed: Feed; bodies: boolean }) {
  const { size, camera } = useThree();
  const buf = useMemo(() => {
    const geo = new THREE.BufferGeometry();
    const raw = new Float32Array(feed.n * 3);
    const mk = (k: number) => new THREE.BufferAttribute(new Float32Array(feed.n * k), k).setUsage(THREE.DynamicDrawUsage);
    geo.setAttribute('position', mk(3));
    geo.setAttribute('tint', mk(3));
    geo.setAttribute('mark', mk(1));
    return { geo, raw };
  }, [feed.n]);
  useEffect(() => () => buf.geo.dispose(), [buf]);
  const mat = useMemo(
    () =>
      new THREE.ShaderMaterial({
        vertexShader: vertex, fragmentShader: fragment, transparent: true, depthWrite: false,
        blending: THREE.AdditiveBlending, uniforms: { uScale: { value: 1 }, uBody: { value: 0 } },
      }),
    [],
  );
  useEffect(() => () => mat.dispose(), [mat]);
  useFrame(({ gl }) => {
    const p = buf.geo.attributes.position as THREE.BufferAttribute;
    const c = buf.geo.attributes.tint as THREE.BufferAttribute;
    const m = buf.geo.attributes.mark as THREE.BufferAttribute;
    feed.read(buf.raw, c.array as Float32Array, m.array as Float32Array);
    const out = p.array as Float32Array;
    for (let i = 0; i < feed.n; i++) {
      out[i * 3] = buf.raw[i * 3];
      out[i * 3 + 1] = buf.raw[i * 3 + 2] + 0.15;
      out[i * 3 + 2] = -buf.raw[i * 3 + 1];
    }
    p.needsUpdate = c.needsUpdate = m.needsUpdate = true;
    const fov = ((camera as THREE.PerspectiveCamera).fov * Math.PI) / 360;
    mat.uniforms.uScale.value = (size.height * gl.getPixelRatio()) / 2 / Math.tan(fov);
    mat.uniforms.uBody.value = bodies ? 1 : 0;
  });
  return <points geometry={buf.geo} material={mat} frustumCulled={false} />;
}

/** Kubah langit saat blue hour: cahaya sisa di cakrawala, biru pekat di atas. */
function Dome() {
  const mat = useMemo(
    () =>
      new THREE.ShaderMaterial({
        side: THREE.BackSide, depthWrite: false,
        vertexShader: 'varying vec3 v; void main(){ v = normalize(position); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }',
        fragmentShader: /* glsl */ `
          varying vec3 v;
          float h(vec2 p){ return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
          void main() {
            float y = v.y;
            vec3 c = mix(vec3(0.018, 0.028, 0.105), vec3(0.0025, 0.004, 0.018), smoothstep(0.0, 0.6, y));
            c += vec3(0.075, 0.034, 0.06) * exp(-abs(y) * 11.0);
            if (y < 0.0) c = mix(c, vec3(0.0024, 0.004, 0.0145), smoothstep(0.0, -0.03, y));
            vec2 g = vec2(atan(v.z, v.x) * 170.0, asin(clamp(y, -1.0, 1.0)) * 170.0);
            float s = h(floor(g));
            float star = step(0.985, s) * fract(s * 913.0) * smoothstep(0.34, 0.05, length(fract(g) - 0.5)) * smoothstep(0.08, 0.5, y);
            gl_FragColor = vec4(c + star * 0.5, 1.0);
            #include <colorspace_fragment>
          }`,
      }),
    [],
  );
  return (
    <mesh material={mat} frustumCulled={false}>
      <sphereGeometry args={[2400, 48, 32]} />
    </mesh>
  );
}

function Ground({ radius, ceiling }: { radius: number; ceiling: number | null }) {
  const circle = (y: number) =>
    Array.from({ length: 97 }, (_, i) => {
      const a = (i / 96) * Math.PI * 2;
      return [Math.cos(a) * radius, y, Math.sin(a) * radius] as [number, number, number];
    });
  return (
    <group>
      <mesh rotation-x={-Math.PI / 2} position-y={-0.3}>
        <circleGeometry args={[2200, 64]} />
        <meshBasicMaterial color="#080d20" />
      </mesh>
      <gridHelper args={[radius * 2, Math.max(2, Math.round((radius * 2) / 20)), '#2b3a78', '#18224c']} />
      {ceiling !== null && (
        <>
          <Line points={circle(0.1)} color="#6f84e8" lineWidth={1.2} transparent opacity={0.8} />
          <Line points={circle(ceiling)} color="#6f84e8" lineWidth={1} transparent opacity={0.35} dashed dashSize={4} gapSize={4} />
        </>
      )}
    </group>
  );
}

function Rig({ view, height, reach }: { view: View; height: number; reach: number }) {
  const { camera, controls } = useThree();
  const last = useRef('');
  useEffect(() => {
    const key = `${view}:${Math.round(height / 25)}:${Math.round(reach / 40)}:${!!controls}`;
    if (last.current === key) return;
    last.current = key;
    const mid = height * 0.5;
    const r = Math.max(reach, height, 40);
    const at: Record<View, [number, number, number]> = {
      audience: [0, 2, r * 1.75],
      angle: [r * 1.15, mid + r * 0.75, r * 1.35],
      top: [0, mid + r * 2.3, 0.01],
      side: [r * 1.9, mid, 0],
    };
    camera.position.set(...at[view]);
    const target = new THREE.Vector3(0, mid, 0);
    camera.lookAt(target);
    const c = controls as unknown as { target: THREE.Vector3; update(): void } | null;
    if (c) {
      c.target.copy(target);
      c.update();
    }
  }, [view, height, reach, controls, camera]);
  return null;
}

export function Sky(props: {
  feed: Feed | null;
  view: View;
  radius: number;
  ceiling: number | null;
  height: number;
  reach: number;
  bodies: boolean;
  label: string;
}) {
  return (
    <div className="sky" role="img" aria-label={props.label}>
      <Canvas
        camera={{ fov: 42, near: 0.5, far: 6000, position: [0, 2, 180] }}
        gl={{ antialias: true, powerPreference: 'high-performance' }}
        dpr={[1, 2]}
      >
        <Dome />
        <Ground radius={props.radius} ceiling={props.ceiling} />
        {props.feed && <Drones feed={props.feed} bodies={props.bodies} />}
        <Rig view={props.view} height={props.height} reach={props.reach} />
        <OrbitControls makeDefault enableDamping dampingFactor={0.12} maxPolarAngle={Math.PI * 0.505} minDistance={8} maxDistance={1500} />
      </Canvas>
    </div>
  );
}
