/**
 * The viewer's evaluator: `show-core` compiled to WebAssembly, the same code
 * the engine uses for validation, simulation and onboard files. The browser
 * never interpolates positions itself.
 */
import wasmUrl from './assets/show.wasm?url';

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  load(ptr: number, len: number): number;
  duration(): number;
  fill(t: number): void;
  positions(): number;
  colors(): number;
  color_of(t: number, d: number): number;
  error_ptr(): number;
  error_len(): number;
}

let module: Promise<WebAssembly.Module> | undefined;

/** One evaluator per loaded show; each owns its own WebAssembly instance. */
export class Evaluator {
  readonly n: number;
  readonly duration: number;
  private constructor(private x: Exports, n: number) {
    this.n = n;
    this.duration = x.duration();
  }

  static async create(bytes: ArrayBuffer): Promise<Evaluator> {
    module ??= WebAssembly.compileStreaming(fetch(wasmUrl));
    const inst = await WebAssembly.instantiate(await module, {});
    const x = inst.exports as unknown as Exports;
    const ptr = x.alloc(bytes.byteLength);
    new Uint8Array(x.memory.buffer, ptr, bytes.byteLength).set(new Uint8Array(bytes));
    const n = x.load(ptr, bytes.byteLength);
    if (n < 0) {
      const msg = new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.error_ptr(), x.error_len()));
      throw new Error(`Data pertunjukan rusak: ${msg}`);
    }
    return new Evaluator(x, n);
  }

  /** Positions (n*3 f32, metres) and colours (n*3 u8) of every drone at `t`.
   * The arrays are views into WebAssembly memory, valid until the next call. */
  at(t: number): { pos: Float32Array; col: Uint8Array } {
    this.x.fill(t);
    return {
      pos: new Float32Array(this.x.memory.buffer, this.x.positions(), this.n * 3),
      col: new Uint8Array(this.x.memory.buffer, this.x.colors(), this.n * 3),
    };
  }

  /** Colour of one drone at `t`. */
  color(t: number, d: number): [number, number, number] {
    const c = this.x.color_of(t, d);
    return [(c >> 16) & 255, (c >> 8) & 255, c & 255];
  }
}
