/**
 * 1-draw-call Instanced WebGL2 Quad Renderer for Talyon Web charts.
 *
 * Mirrors `crates/talyon-chart-gpu`'s packed 32-byte `GpuQuad` layout
 * (`x, y, w, h, r, g, b, a` in a single pre-allocated `Float32Array`):
 * every grid line, axis backdrop, volume bar, VPVR bin, candle wick, and
 * candle body is streamed into one GPU vertex buffer and drawn with a single
 * `gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count)` call per frame.
 *
 * Falls back cleanly (`WebGL2QuadRenderer.create` returns `null`) whenever
 * WebGL2 is unavailable (jsdom, headless tests, old browsers, lost context).
 */

export const QUAD_STRIDE = 8; // x, y, w, h, r, g, b, a (32 bytes = 8 float32s)
export type Rgba = readonly [number, number, number, number];

const colorCache = new Map<string, Rgba>();
const DEFAULT_RGBA: Rgba = [0, 0, 0, 1];

/** Parse CSS `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(...)`, or `rgba(...)` into normalized [0..1] RGBA. */
export function parseCssColor(css: string): Rgba {
  const cached = colorCache.get(css);
  if (cached) return cached;

  const s = css.trim();
  let out: Rgba = DEFAULT_RGBA;

  if (s.startsWith("#")) {
    const hex = s.slice(1);
    if (hex.length === 3 || hex.length === 4) {
      const r = parseInt(hex[0]! + hex[0]!, 16);
      const g = parseInt(hex[1]! + hex[1]!, 16);
      const b = parseInt(hex[2]! + hex[2]!, 16);
      const a = hex.length === 4 ? parseInt(hex[3]! + hex[3]!, 16) : 255;
      if (!Number.isNaN(r + g + b + a)) out = [r / 255, g / 255, b / 255, a / 255];
    } else if (hex.length === 6 || hex.length === 8) {
      const r = parseInt(hex.slice(0, 2), 16);
      const g = parseInt(hex.slice(2, 4), 16);
      const b = parseInt(hex.slice(4, 6), 16);
      const a = hex.length === 8 ? parseInt(hex.slice(6, 8), 16) : 255;
      if (!Number.isNaN(r + g + b + a)) out = [r / 255, g / 255, b / 255, a / 255];
    }
  } else {
    const m = /^rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)(?:\s*[,/]\s*([0-9.]+%?))?\s*\)$/i.exec(s);
    if (m) {
      const r = Math.min(255, Math.max(0, Number(m[1]))) / 255;
      const g = Math.min(255, Math.max(0, Number(m[2]))) / 255;
      const b = Math.min(255, Math.max(0, Number(m[3]))) / 255;
      let a = 1;
      if (m[4] !== undefined) {
        a = m[4].endsWith("%") ? Number(m[4].slice(0, -1)) / 100 : Number(m[4]);
        a = Math.min(1, Math.max(0, Number.isFinite(a) ? a : 1));
      }
      if (Number.isFinite(r + g + b + a)) out = [r, g, b, a];
    }
  }

  if (colorCache.size < 512) colorCache.set(css, out);
  return out;
}

/**
 * Zero-allocation CPU-side packed quad batch (`[x, y, w, h, r, g, b, a]` per quad).
 * Reused across frames via `reset()` to eliminate GC pauses at 120–240fps.
 */
export class QuadBatch {
  private buf: Float32Array;
  private cap: number;
  private len = 0;

  constructor(initialQuads = 2048) {
    this.cap = Math.max(64, initialQuads);
    this.buf = new Float32Array(this.cap * QUAD_STRIDE);
  }

  get count(): number {
    return this.len;
  }

  reset(): void {
    this.len = 0;
  }

  private ensure(extra = 1): void {
    if (this.len + extra <= this.cap) return;
    let next = this.cap * 2;
    while (next < this.len + extra) next *= 2;
    const grown = new Float32Array(next * QUAD_STRIDE);
    grown.set(this.buf.subarray(0, this.len * QUAD_STRIDE));
    this.buf = grown;
    this.cap = next;
  }

  pushRgba(x: number, y: number, w: number, h: number, rgba: Rgba, alphaMul = 1): void {
    if (!(w > 0 && h > 0) || !Number.isFinite(x + y + w + h)) return;
    this.ensure(1);
    const o = this.len * QUAD_STRIDE;
    const b = this.buf;
    b[o] = x;
    b[o + 1] = y;
    b[o + 2] = w;
    b[o + 3] = h;
    b[o + 4] = rgba[0];
    b[o + 5] = rgba[1];
    b[o + 6] = rgba[2];
    b[o + 7] = rgba[3] * alphaMul;
    this.len += 1;
  }

  pushColor(x: number, y: number, w: number, h: number, cssColor: string, alphaMul = 1): void {
    this.pushRgba(x, y, w, h, parseCssColor(cssColor), alphaMul);
  }

  /** Push a rectangle clipped strictly to `[clipX, clipX+clipW] x [clipY, clipY+clipH]`. */
  pushClippedColor(
    x: number,
    y: number,
    w: number,
    h: number,
    clipX: number,
    clipY: number,
    clipW: number,
    clipH: number,
    cssColor: string,
    alphaMul = 1,
  ): void {
    const x0 = Math.max(x, clipX);
    const y0 = Math.max(y, clipY);
    const x1 = Math.min(x + w, clipX + clipW);
    const y1 = Math.min(y + h, clipY + clipH);
    const cw = x1 - x0;
    const ch = y1 - y0;
    if (cw > 0 && ch > 0) {
      this.pushRgba(x0, y0, cw, ch, parseCssColor(cssColor), alphaMul);
    }
  }

  /** Push a 1px-border hollow box clipped to the plot region (4 crisp edges). */
  pushHollowClipped(
    x: number,
    y: number,
    w: number,
    h: number,
    border: number,
    clipX: number,
    clipY: number,
    clipW: number,
    clipH: number,
    fillColor: string,
    strokeColor: string,
  ): void {
    this.pushClippedColor(x, y, w, h, clipX, clipY, clipW, clipH, fillColor);
    const t = Math.min(border, w * 0.5, h * 0.5);
    if (t <= 0) return;
    this.pushClippedColor(x, y, w, t, clipX, clipY, clipW, clipH, strokeColor);
    this.pushClippedColor(x, y + h - t, w, t, clipX, clipY, clipW, clipH, strokeColor);
    this.pushClippedColor(x, y, t, h, clipX, clipY, clipW, clipH, strokeColor);
    this.pushClippedColor(x + w - t, y, t, h, clipX, clipY, clipW, clipH, strokeColor);
  }

  /** Tight Float32Array view covering only the active quads. */
  view(): Float32Array {
    return this.buf.subarray(0, this.len * QUAD_STRIDE);
  }
}

const VERT_SRC = `#version 300 es
precision highp float;

layout(location = 0) in vec4 a_rect;
layout(location = 1) in vec4 a_color;

uniform vec2 u_resolution;

out vec4 v_color;

void main() {
  // 4-vertex triangle strip covering unit square [0..1] x [0..1]
  vec2 corner = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
  vec2 px = a_rect.xy + corner * a_rect.zw;
  vec2 ndc = (px / u_resolution) * 2.0 - 1.0;
  gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
  v_color = a_color;
}
`;

const FRAG_SRC = `#version 300 es
precision mediump float;

in vec4 v_color;
out vec4 fragColor;

void main() {
  fragColor = v_color;
}
`;

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, src);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

export class WebGL2QuadRenderer {
  private readonly gl: WebGL2RenderingContext;
  private readonly canvas: HTMLCanvasElement;
  private readonly program: WebGLProgram;
  private readonly vao: WebGLVertexArrayObject;
  private readonly vbo: WebGLBuffer;
  private readonly uResolution: WebGLUniformLocation;
  private vboByteCap = 0;
  private contextLost = false;
  private readonly onLost: (e: Event) => void;
  private readonly onRestored: () => void;

  private constructor(
    canvas: HTMLCanvasElement,
    gl: WebGL2RenderingContext,
    program: WebGLProgram,
    vao: WebGLVertexArrayObject,
    vbo: WebGLBuffer,
    uResolution: WebGLUniformLocation,
  ) {
    this.canvas = canvas;
    this.gl = gl;
    this.program = program;
    this.vao = vao;
    this.vbo = vbo;
    this.uResolution = uResolution;

    this.onLost = (e: Event) => {
      e.preventDefault();
      this.contextLost = true;
    };
    this.onRestored = () => {
      this.contextLost = false;
    };
    canvas.addEventListener("webglcontextlost", this.onLost);
    canvas.addEventListener("webglcontextrestored", this.onRestored);
  }

  static create(canvas: HTMLCanvasElement): WebGL2QuadRenderer | null {
    if (typeof WebGL2RenderingContext === "undefined") return null;
    let gl: WebGL2RenderingContext | null = null;
    try {
      gl = canvas.getContext("webgl2", {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        powerPreference: "high-performance",
        preserveDrawingBuffer: false,
      });
    } catch {
      return null;
    }
    if (!gl) return null;

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
    if (!vs || !fs) {
      if (vs) gl.deleteShader(vs);
      if (fs) gl.deleteShader(fs);
      return null;
    }

    const program = gl.createProgram();
    if (!program) {
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      return null;
    }
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    gl.deleteShader(vs);
    gl.deleteShader(fs);

    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      return null;
    }

    const uResolution = gl.getUniformLocation(program, "u_resolution");
    const vao = gl.createVertexArray();
    const vbo = gl.createBuffer();
    if (!uResolution || !vao || !vbo) {
      if (vao) gl.deleteVertexArray(vao);
      if (vbo) gl.deleteBuffer(vbo);
      gl.deleteProgram(program);
      return null;
    }

    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    const strideBytes = QUAD_STRIDE * 4;
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, strideBytes, 0);
    gl.vertexAttribDivisor(0, 1);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 4, gl.FLOAT, false, strideBytes, 16);
    gl.vertexAttribDivisor(1, 1);
    gl.bindVertexArray(null);

    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

    return new WebGL2QuadRenderer(canvas, gl, program, vao, vbo, uResolution);
  }

  get isActive(): boolean {
    return !this.contextLost && !this.gl.isContextLost();
  }

  /**
   * Clear with `bgCss` and draw every quad in `batch` in a single instanced GPU draw call.
   * Returns `true` if rendered on GPU, `false` if caller should fall back to 2D Canvas.
   */
  render(width: number, height: number, dpr: number, bgCss: string, batch: QuadBatch): boolean {
    if (!this.isActive || width <= 0 || height <= 0) return false;
    const gl = this.gl;

    const targetW = Math.max(1, Math.floor(width * dpr));
    const targetH = Math.max(1, Math.floor(height * dpr));
    if (this.canvas.width !== targetW || this.canvas.height !== targetH) {
      this.canvas.width = targetW;
      this.canvas.height = targetH;
    }

    gl.viewport(0, 0, targetW, targetH);
    const bg = parseCssColor(bgCss);
    gl.clearColor(bg[0], bg[1], bg[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT);

    const count = batch.count;
    if (count === 0) return true;

    const data = batch.view();
    gl.useProgram(this.program);
    gl.uniform2f(this.uResolution, width, height);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.vbo);

    if (data.byteLength > this.vboByteCap) {
      this.vboByteCap = Math.max(data.byteLength, this.vboByteCap * 2, 65536);
      gl.bufferData(gl.ARRAY_BUFFER, this.vboByteCap, gl.DYNAMIC_DRAW);
    }
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, data);

    // 1 draw call for the entire chart frame (grid + volume + VPVR + wicks + bodies)
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    gl.bindVertexArray(null);
    return true;
  }

  dispose(): void {
    this.canvas.removeEventListener("webglcontextlost", this.onLost);
    this.canvas.removeEventListener("webglcontextrestored", this.onRestored);
    const gl = this.gl;
    if (!gl.isContextLost()) {
      gl.deleteBuffer(this.vbo);
      gl.deleteVertexArray(this.vao);
      gl.deleteProgram(this.program);
    }
  }
}
