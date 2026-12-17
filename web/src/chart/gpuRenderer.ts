/**
 * 2-draw-call Instanced WebGL2 Chart Renderer for Talyon Web charts.
 *
 * Mirrors `crates/talyon-chart-gpu`'s packed 32-byte `GpuQuad` layout
 * (`x, y, w, h, r, g, b, a`) plus a 36-byte instanced SDF anti-aliased line
 * segment pass (`x1, y1, x2, y2, width, r, g, b, a`):
 * - Draw call 1: every grid line, axis backdrop, volume bar, VPVR bin, wick,
 *   and candle body in ONE `gl.drawArraysInstanced` call.
 * - Draw call 2: every solid indicator curve (EMA20/50/200, VWAP, Bollinger,
 *   SuperTrend, Compare, Line series) in ONE anti-aliased instanced draw call.
 *
 * Falls back cleanly (`WebGL2QuadRenderer.create` returns `null`) whenever
 * WebGL2 is unavailable (jsdom, headless tests, old browsers, lost context).
 */

export const QUAD_STRIDE = 8; // x, y, w, h, r, g, b, a (32 bytes)
export const LINE_STRIDE = 9; // x1, y1, x2, y2, width, r, g, b, a (36 bytes)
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

  /** Push a crisp hollow box clipped to the plot region (4 edges). */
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

/**
 * Zero-allocation CPU-side packed instanced line-segment batch
 * (`[x1, y1, x2, y2, width, r, g, b, a]` per segment).
 */
export class LineBatch {
  private buf: Float32Array;
  private cap: number;
  private len = 0;

  constructor(initialSegments = 2048) {
    this.cap = Math.max(64, initialSegments);
    this.buf = new Float32Array(this.cap * LINE_STRIDE);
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
    const grown = new Float32Array(next * LINE_STRIDE);
    grown.set(this.buf.subarray(0, this.len * LINE_STRIDE));
    this.buf = grown;
    this.cap = next;
  }

  pushSegmentRgba(
    x1: number,
    y1: number,
    x2: number,
    y2: number,
    width: number,
    rgba: Rgba,
    alphaMul = 1,
  ): void {
    if (!(width > 0) || !Number.isFinite(x1 + y1 + x2 + y2 + width)) return;
    this.ensure(1);
    const o = this.len * LINE_STRIDE;
    const b = this.buf;
    b[o] = x1;
    b[o + 1] = y1;
    b[o + 2] = x2;
    b[o + 3] = y2;
    b[o + 4] = width;
    b[o + 5] = rgba[0];
    b[o + 6] = rgba[1];
    b[o + 7] = rgba[2];
    b[o + 8] = rgba[3] * alphaMul;
    this.len += 1;
  }

  pushSegment(
    x1: number,
    y1: number,
    x2: number,
    y2: number,
    width: number,
    cssColor: string,
    alphaMul = 1,
  ): void {
    this.pushSegmentRgba(x1, y1, x2, y2, width, parseCssColor(cssColor), alphaMul);
  }

  view(): Float32Array {
    return this.buf.subarray(0, this.len * LINE_STRIDE);
  }
}

const QUAD_VERT_SRC = `#version 300 es
precision highp float;

layout(location = 0) in vec4 a_rect;
layout(location = 1) in vec4 a_color;

uniform vec2 u_resolution;

out vec4 v_color;

void main() {
  vec2 corner = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
  vec2 px = a_rect.xy + corner * a_rect.zw;
  vec2 ndc = (px / u_resolution) * 2.0 - 1.0;
  gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
  v_color = a_color;
}
`;

const QUAD_FRAG_SRC = `#version 300 es
precision mediump float;

in vec4 v_color;
out vec4 fragColor;

void main() {
  fragColor = v_color;
}
`;

const LINE_VERT_SRC = `#version 300 es
precision highp float;

layout(location = 0) in vec4 a_pts;   // x1, y1, x2, y2
layout(location = 1) in float a_width;
layout(location = 2) in vec4 a_color;

uniform vec2 u_resolution;

out vec4 v_color;
out float v_edge;
out float v_half_w;

void main() {
  vec2 p1 = a_pts.xy;
  vec2 p2 = a_pts.zw;
  vec2 dir = p2 - p1;
  float len = length(dir);
  vec2 unit = len > 1e-4 ? dir / len : vec2(1.0, 0.0);
  vec2 perp = vec2(-unit.y, unit.x);

  float halfW = max(0.5, a_width * 0.5);
  float aa = 0.75;
  float ext = halfW + aa;

  float along = float(gl_VertexID & 1);
  float across = float((gl_VertexID >> 1) & 1) * 2.0 - 1.0;

  vec2 base = mix(p1 - unit * (halfW * 0.4), p2 + unit * (halfW * 0.4), along);
  vec2 px = base + perp * (across * ext);
  vec2 ndc = (px / u_resolution) * 2.0 - 1.0;
  gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);

  v_color = a_color;
  v_edge = across * ext;
  v_half_w = halfW;
}
`;

const LINE_FRAG_SRC = `#version 300 es
precision mediump float;

in vec4 v_color;
in float v_edge;
in float v_half_w;
out vec4 fragColor;

void main() {
  float dist = abs(v_edge) - v_half_w;
  float alpha = 1.0 - smoothstep(-0.35, 0.75, dist);
  fragColor = vec4(v_color.rgb, v_color.a * alpha);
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

function linkProgram(gl: WebGL2RenderingContext, vsSrc: string, fsSrc: string): WebGLProgram | null {
  const vs = compileShader(gl, gl.VERTEX_SHADER, vsSrc);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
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
  return program;
}

export class WebGL2QuadRenderer {
  private readonly gl: WebGL2RenderingContext;
  private readonly canvas: HTMLCanvasElement;
  private readonly quadProg: WebGLProgram;
  private readonly quadVao: WebGLVertexArrayObject;
  private readonly quadVbo: WebGLBuffer;
  private readonly quadResLoc: WebGLUniformLocation;
  private readonly lineProg: WebGLProgram;
  private readonly lineVao: WebGLVertexArrayObject;
  private readonly lineVbo: WebGLBuffer;
  private readonly lineResLoc: WebGLUniformLocation;
  private quadVboByteCap = 0;
  private lineVboByteCap = 0;
  private contextLost = false;
  private readonly onLost: (e: Event) => void;
  private readonly onRestored: () => void;

  private constructor(
    canvas: HTMLCanvasElement,
    gl: WebGL2RenderingContext,
    quadProg: WebGLProgram,
    quadVao: WebGLVertexArrayObject,
    quadVbo: WebGLBuffer,
    quadResLoc: WebGLUniformLocation,
    lineProg: WebGLProgram,
    lineVao: WebGLVertexArrayObject,
    lineVbo: WebGLBuffer,
    lineResLoc: WebGLUniformLocation,
  ) {
    this.canvas = canvas;
    this.gl = gl;
    this.quadProg = quadProg;
    this.quadVao = quadVao;
    this.quadVbo = quadVbo;
    this.quadResLoc = quadResLoc;
    this.lineProg = lineProg;
    this.lineVao = lineVao;
    this.lineVbo = lineVbo;
    this.lineResLoc = lineResLoc;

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

    const quadProg = linkProgram(gl, QUAD_VERT_SRC, QUAD_FRAG_SRC);
    const lineProg = linkProgram(gl, LINE_VERT_SRC, LINE_FRAG_SRC);
    if (!quadProg || !lineProg) {
      if (quadProg) gl.deleteProgram(quadProg);
      if (lineProg) gl.deleteProgram(lineProg);
      return null;
    }

    const quadResLoc = gl.getUniformLocation(quadProg, "u_resolution");
    const lineResLoc = gl.getUniformLocation(lineProg, "u_resolution");
    const quadVao = gl.createVertexArray();
    const quadVbo = gl.createBuffer();
    const lineVao = gl.createVertexArray();
    const lineVbo = gl.createBuffer();
    if (!quadResLoc || !lineResLoc || !quadVao || !quadVbo || !lineVao || !lineVbo) {
      if (quadVao) gl.deleteVertexArray(quadVao);
      if (quadVbo) gl.deleteBuffer(quadVbo);
      if (lineVao) gl.deleteVertexArray(lineVao);
      if (lineVbo) gl.deleteBuffer(lineVbo);
      gl.deleteProgram(quadProg);
      gl.deleteProgram(lineProg);
      return null;
    }

    // Quad VAO (8 floats = 32 bytes per instance)
    gl.bindVertexArray(quadVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, quadVbo);
    const qStride = QUAD_STRIDE * 4;
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, qStride, 0);
    gl.vertexAttribDivisor(0, 1);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 4, gl.FLOAT, false, qStride, 16);
    gl.vertexAttribDivisor(1, 1);

    // Line VAO (9 floats = 36 bytes per instance)
    gl.bindVertexArray(lineVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, lineVbo);
    const lStride = LINE_STRIDE * 4;
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, lStride, 0);
    gl.vertexAttribDivisor(0, 1);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 1, gl.FLOAT, false, lStride, 16);
    gl.vertexAttribDivisor(1, 1);
    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 4, gl.FLOAT, false, lStride, 20);
    gl.vertexAttribDivisor(2, 1);
    gl.bindVertexArray(null);

    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

    return new WebGL2QuadRenderer(
      canvas,
      gl,
      quadProg,
      quadVao,
      quadVbo,
      quadResLoc,
      lineProg,
      lineVao,
      lineVbo,
      lineResLoc,
    );
  }

  get isActive(): boolean {
    return !this.contextLost && !this.gl.isContextLost();
  }

  /**
   * Clear with `bgCss`, draw all quads in 1 instanced call, then optionally draw
   * all anti-aliased line segments clipped strictly to `[0, 0, plotW, plotH]` in 1 call.
   */
  render(
    width: number,
    height: number,
    dpr: number,
    bgCss: string,
    batch: QuadBatch,
    lines?: LineBatch,
    clip?: { plotW: number; plotH: number },
  ): boolean {
    if (!this.isActive || width <= 0 || height <= 0) return false;
    const gl = this.gl;

    const targetW = Math.max(1, Math.floor(width * dpr));
    const targetH = Math.max(1, Math.floor(height * dpr));
    if (this.canvas.width !== targetW || this.canvas.height !== targetH) {
      this.canvas.width = targetW;
      this.canvas.height = targetH;
    }

    gl.disable(gl.SCISSOR_TEST);
    gl.viewport(0, 0, targetW, targetH);
    const bg = parseCssColor(bgCss);
    gl.clearColor(bg[0], bg[1], bg[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT);

    if (batch.count > 0) {
      const data = batch.view();
      gl.useProgram(this.quadProg);
      gl.uniform2f(this.quadResLoc, width, height);
      gl.bindVertexArray(this.quadVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.quadVbo);

      if (data.byteLength > this.quadVboByteCap) {
        this.quadVboByteCap = Math.max(data.byteLength, this.quadVboByteCap * 2, 65536);
        gl.bufferData(gl.ARRAY_BUFFER, this.quadVboByteCap, gl.DYNAMIC_DRAW);
      }
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, data);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, batch.count);
    }

    if (lines && lines.count > 0) {
      if (clip) {
        const scW = Math.max(0, Math.floor(clip.plotW * dpr));
        const scH = Math.max(0, Math.floor(clip.plotH * dpr));
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(0, Math.max(0, targetH - scH), scW, scH);
      }
      const lData = lines.view();
      gl.useProgram(this.lineProg);
      gl.uniform2f(this.lineResLoc, width, height);
      gl.bindVertexArray(this.lineVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.lineVbo);

      if (lData.byteLength > this.lineVboByteCap) {
        this.lineVboByteCap = Math.max(lData.byteLength, this.lineVboByteCap * 2, 65536);
        gl.bufferData(gl.ARRAY_BUFFER, this.lineVboByteCap, gl.DYNAMIC_DRAW);
      }
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, lData);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, lines.count);
      if (clip) gl.disable(gl.SCISSOR_TEST);
    }

    gl.bindVertexArray(null);
    return true;
  }

  dispose(): void {
    this.canvas.removeEventListener("webglcontextlost", this.onLost);
    this.canvas.removeEventListener("webglcontextrestored", this.onRestored);
    const gl = this.gl;
    if (!gl.isContextLost()) {
      gl.deleteBuffer(this.quadVbo);
      gl.deleteVertexArray(this.quadVao);
      gl.deleteProgram(this.quadProg);
      gl.deleteBuffer(this.lineVbo);
      gl.deleteVertexArray(this.lineVao);
      gl.deleteProgram(this.lineProg);
    }
  }
}
