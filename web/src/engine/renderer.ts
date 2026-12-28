import * as shader from "./shaders";
import { Atlas } from "./text_atlas";
import { secondsUntilTick } from "./timer";
import {
  apps,
  Camera,
  curve,
  H,
  input,
  output,
  Spatial,
  tags,
  W,
  type Graph,
  type Point,
} from "./spatial";
import { Interaction, Nodes, PulseRing, type Remote } from "./buffers";

type GL = WebGL2RenderingContext;
type Target = { fb: WebGLFramebuffer; tex: WebGLTexture; w: number; h: number };
const colors = [
  "#235fa3",
  "#12705b",
  "#884d13",
  "#5344a7",
  "#a33c20",
  "#3161a0",
];
const rgb = (hex: string) =>
  [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
const accents = colors.map(rgb);
const labels = [
  "Idle",
  "Waiting for inputs",
  "Queued",
  "Review",
  "Running",
  "Committed",
  "Failed",
  "Cancelled",
];
const duration = (n: number) =>
  n < 1000
    ? `${n} µs`
    : n < 1000000
      ? `${(n / 1000).toFixed(1)} ms`
      : `${(n / 1e6).toFixed(2)} s`;

class Pass {
  private gl: GL;
  private program: WebGLProgram;
  private vao: WebGLVertexArrayObject;
  private buffer: WebGLBuffer;
  private uniforms = new Map<string, WebGLUniformLocation | null>();
  private bytes = 0;
  private stride = 0;
  count = 0;
  constructor(gl: GL, vert: string, frag: string, layout: number[] = []) {
    this.gl = gl;
    this.program = gl.createProgram()!;
    const compile = (type: number, src: string) => {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS))
        throw new Error(gl.getShaderInfoLog(s) ?? "Shader compilation failed");
      gl.attachShader(this.program, s);
      gl.deleteShader(s);
    };
    compile(gl.VERTEX_SHADER, shader.vertexHeader + vert);
    compile(gl.FRAGMENT_SHADER, shader.header + frag);
    gl.linkProgram(this.program);
    if (!gl.getProgramParameter(this.program, gl.LINK_STATUS))
      throw Error(gl.getProgramInfoLog(this.program) ?? "Link failed");
    this.vao = gl.createVertexArray()!;
    this.buffer = gl.createBuffer()!;
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
    this.stride = layout.reduce((s, n) => s + Math.abs(n), 0);
    let offset = 0;
    layout.forEach((n, i) => {
      if (n !== 0) {
        gl.enableVertexAttribArray(i);
        if (n < 0)
          gl.vertexAttribIPointer(
            i,
            -n,
            gl.UNSIGNED_INT,
            this.stride * 4,
            offset,
          );
        else
          gl.vertexAttribPointer(
            i,
            n,
            gl.FLOAT,
            false,
            this.stride * 4,
            offset,
          );
        gl.vertexAttribDivisor(i, 1);
      }
      offset += Math.abs(n) * 4;
    });
  }
  use() {
    this.gl.useProgram(this.program);
    this.gl.bindVertexArray(this.vao);
    return this;
  }
  u(name: string) {
    if (!this.uniforms.has(name))
      this.uniforms.set(name, this.gl.getUniformLocation(this.program, name));
    return this.uniforms.get(name)!;
  }
  upload(data: Float32Array, lo = 0, hi = data.length / this.stride) {
    const gl = this.gl;
    this.count = data.length / this.stride;
    if (!this.count || lo >= hi) return;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
    if (data.byteLength > this.bytes) {
      this.bytes = Math.max(data.byteLength, this.bytes * 2);
      gl.bufferData(gl.ARRAY_BUFFER, this.bytes, gl.DYNAMIC_DRAW);
      lo = 0;
      hi = this.count;
    }
    gl.bufferSubData(
      gl.ARRAY_BUFFER,
      lo * this.stride * 4,
      data,
      lo * this.stride,
      (hi - lo) * this.stride,
    );
  }
  draw(vertices = 4) {
    if (this.count)
      this.gl.drawArraysInstanced(
        this.gl.TRIANGLE_STRIP,
        0,
        vertices,
        this.count,
      );
  }
  destroy() {
    this.gl.deleteBuffer(this.buffer);
    this.gl.deleteVertexArray(this.vao);
    this.gl.deleteProgram(this.program);
  }
}

export class Renderer {
  private gl: GL;
  private atlas: Atlas;
  private grid: Pass;
  private edges: Pass;
  private nodes: Pass;
  private text: Pass;
  private overlay: Pass;
  private blur: Pass;
  private composite: Pass;
  private fields: WebGLBuffer;
  private active = new Float32Array(64);
  private indices: WebGLBuffer;
  private targets: Target[] = [];
  private hdr: boolean;
  private edgeData = new Float32Array(0);
  private edgeBits = new Uint32Array(0);
  constructor(canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
    });
    if (!gl) throw Error("WebGL2 is required for the spatial canvas");
    this.gl = gl;
    this.hdr = !!gl.getExtension("EXT_color_buffer_float");
    this.grid = new Pass(gl, shader.fullscreen, shader.grid);
    this.fields = gl.createBuffer()!;
    gl.bindBufferBase(gl.UNIFORM_BUFFER, 0, this.fields);
    gl.bufferData(gl.UNIFORM_BUFFER, this.active.byteLength, gl.DYNAMIC_DRAW);
    this.edges = new Pass(
      gl,
      shader.edgeVertex,
      shader.edgeFragment,
      [4, 4, -1, 2, 3],
    );
    // Skip the packed telemetry word at offset 36 via a spare attribute.
    this.nodes = new Pass(
      gl,
      shader.nodeVertex,
      shader.nodeFragment,
      [4, -1, 2, -2, 1, 2],
    );
    this.indices = gl.createBuffer()!;
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.indices);
    gl.bufferData(
      gl.ELEMENT_ARRAY_BUFFER,
      new Uint16Array([0, 1, 2, 2, 1, 3]),
      gl.STATIC_DRAW,
    );
    this.overlay = new Pass(
      gl,
      shader.overlayVertex,
      shader.overlayFragment,
      [4, 4, 1],
    );
    this.text = new Pass(gl, shader.labelVertex, shader.labelFragment, [4, 4]);
    this.blur = new Pass(gl, shader.fullscreen, shader.blur);
    this.composite = new Pass(gl, shader.fullscreen, shader.composite);
    this.atlas = new Atlas(gl);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
  }
  private clearTargets() {
    for (const t of this.targets) {
      this.gl.deleteFramebuffer(t.fb);
      this.gl.deleteTexture(t.tex);
    }
    this.targets = [];
  }
  private resize() {
    const gl = this.gl;
    let w = gl.drawingBufferWidth,
      h = gl.drawingBufferHeight;
    if (this.targets[0]?.w === w && this.targets[0].h === h) return;
    this.clearTargets();
    for (let i = 0; i < 5; i++) {
      const fb = gl.createFramebuffer()!,
        tex = gl.createTexture()!;
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texStorage2D(
        gl.TEXTURE_2D,
        1,
        i && this.hdr ? gl.RGBA16F : gl.RGBA8,
        w,
        h,
      );
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
      gl.framebufferTexture2D(
        gl.FRAMEBUFFER,
        gl.COLOR_ATTACHMENT0,
        gl.TEXTURE_2D,
        tex,
        0,
      );
      this.targets.push({ fb, tex, w, h });
      if (
        gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE
      ) {
        this.clearTargets();
        if (this.hdr) {
          this.hdr = false;
          this.resize();
          return;
        }
        throw Error("Framebuffer unavailable");
      }
      w = Math.max(1, w >> 1);
      h = Math.max(1, h >> 1);
    }
  }
  private target(i: number) {
    const gl = this.gl,
      t = this.targets[i];
    gl.bindFramebuffer(gl.FRAMEBUFFER, t?.fb ?? null);
    gl.viewport(
      0,
      0,
      t?.w ?? gl.drawingBufferWidth,
      t?.h ?? gl.drawingBufferHeight,
    );
  }
  render(
    camera: Camera,
    graph: Graph,
    space: Spatial,
    ui: Interaction,
    nodes: Nodes,
    pulses: PulseRing,
    peers: Iterable<Remote>,
    now: number,
    reduced: boolean,
    locked = false,
    readings = new Map<string, string>(),
  ) {
    const gl = this.gl,
      z = camera.z,
      dpr = gl.drawingBufferWidth / camera.w;
    gl.activeTexture(gl.TEXTURE0);
    this.resize();
    const use = (pass: Pass, emissive = false) => {
      pass.use();
      gl.uniform2f(pass.u("size"), camera.w, camera.h);
      gl.uniform2f(pass.u("camera"), camera.x, camera.y);
      gl.uniform1f(pass.u("zoom"), z);
      gl.uniform1f(pass.u("dpr"), dpr);
      gl.uniform1f(pass.u("clock"), reduced ? 0 : now * 0.001);
      gl.uniform1i(pass.u("glow"), +emissive);
    };
    const rims = new Map<string, number>(),
      drag = new Map<string, Point>();
    const marks: number[] = [],
      names: { p: Point; text: string; color: string }[] = [];
    const wires: { id: string; to: Point; color: number[] }[] = [];
    if (ui.wire)
      wires.push({
        id: ui.wire.id,
        to: ui.wire.target,
        color: accents[ui.wire.reason ? 4 : 0],
      });
    for (const peer of peers) {
      const idx = peer.color_idx % 6;
      if (peer.pos) {
        const p = camera.screen(peer.pos);
        marks.push(p.x - 5, p.y - 5, 10, 10, ...accents[idx], 1, 1);
        names.push({ p, text: peer.handle, color: colors[idx] });
      }
      for (const item of peer.items) {
        const b = graph.boxes[item.slot];
        if (!b) continue;
        rims.set(b.id, idx + 1);
        if (peer.kind === 1 && !ui.selected.has(b.id)) drag.set(b.id, item);
        if (peer.kind === 2)
          wires.push({ id: b.id, to: item, color: accents[idx] });
      }
    }
    const point = (id: string) => drag.get(id) ?? space.bounds.get(id)!;
    let running = 0,
      animated = false,
      shine = !!wires.length || !!ui.selected.size || !!ui.hover.part;
    const visible: number[] = [];
    for (let i = 0; i < graph.boxes.length; i++) {
      const b = graph.boxes[i],
        p = point(b.id);
      nodes.sync(i, p, b.id, ui, rims.get(b.id) ?? 0, now);
      const s = camera.screen(p);
      if (
        s.x + W * z < -20 ||
        s.x > camera.w + 20 ||
        s.y + H * z < -20 ||
        s.y > camera.h + 20
      )
        continue;
      visible.push(i);
      const state = nodes.u[i * 12 + 4] & 15;
      if (state === 4 && running < 16)
        this.active.set(
          [p.x + W * 0.5, p.y + H * 0.5, +b.app_id.startsWith("ai_"), 0],
          running++ * 4,
        );
      if (!locked && (state === 4 || nodes.f[i * 12 + 6] < 0.6))
        animated = true;
      if (animated || state === 6) shine = true;
    }
    this.nodes.upload(nodes.f, nodes.lo, nodes.hi);
    nodes.lo = Infinity;
    nodes.hi = 0;
    const capacity = (space.edges.size + wires.length + 2048) * 14;
    if (capacity > this.edgeData.length) {
      this.edgeData = new Float32Array(capacity * 2);
      this.edgeBits = new Uint32Array(this.edgeData.buffer);
    }
    let off = 0;
    const edge = (
      c: number[],
      bits: number,
      color: number[],
      t = -1,
      intensity = 1,
    ) => {
      this.edgeData.set(c, off);
      this.edgeBits[off + 8] = bits;
      this.edgeData[off + 9] = t;
      this.edgeData[off + 10] = intensity;
      this.edgeData.set(color, off + 11);
      off += 14;
    };
    const path = (id: string) => {
      const e = space.edges.get(id)!;
      return drag.has(e.source_box_id) || drag.has(e.dest_box_id)
        ? curve(output(point(e.source_box_id)), input(point(e.dest_box_id)))
        : space.curves.get(id)!;
    };
    for (const [id, e] of space.edges) {
      const active =
        graph.box_states[e.source_box_id]?.state === 4 &&
        space.boxes.get(e.source_box_id)!.app_id.startsWith("ai_");
      const policy = space.boxes.get(e.dest_box_id)?.config?.inputs?.[e.alias];
      if (
        z > 0.55 &&
        (ui.edge === id || ui.hover.id === id)
      ) {
        const c = path(id);
        const x = (c[0] + c[6] + 3 * (c[2] + c[4])) / 8;
        const y = (c[1] + c[7] + 3 * (c[3] + c[5])) / 8;
        const label = e.kind === "trigger" ? "Starts this" : e.alias;
        // Sit on the side the wire is bending away from.
        const rising = c[7] < c[1];
        const mid = camera.screen({ x, y });
        names.push({
          p: { x: mid.x + 13, y: mid.y + (rising ? 8 : -20) },
          text: label,
          color: "#465866",
        });
      }
      edge(
        path(id),
        (policy?.trigger === "reference" ? 1 : 0) |
          (ui.edge === id || ui.hover.id === id ? 2 : 0) |
          (active ? 4 : 0) |
          (e.enabled === false ? 8 : 0),
        accents[active ? 3 : 0],
      );
    }
    for (const w of wires)
      if (space.boxes.has(w.id))
        edge(curve(output(point(w.id)), w.to), 2, w.color);
    const pulsing =
      !reduced &&
      pulses.visit(now, (id, kind, t, value) => {
        if (space.edges.has(id))
          edge(
            path(id),
            (kind === 1 ? 1 : 0) | 16,
            accents[kind === 2 ? 3 : 0],
            t,
            value,
          );
      });
    this.edges.upload(this.edgeData.subarray(0, off));
    const geometry = (glow: boolean) => {
      gl.enable(gl.BLEND);
      use(this.edges, glow);
      this.edges.draw(98);
      use(this.nodes, glow);
      gl.uniform1i(this.nodes.u("canRun"), +!locked);
      if (graph.boxes.length > 80 && this.nodes.count)
        gl.drawElementsInstanced(
          gl.TRIANGLES,
          6,
          gl.UNSIGNED_SHORT,
          0,
          this.nodes.count,
        );
    };
    this.target(0);
    gl.disable(gl.BLEND);
    use(this.grid);
    gl.bindBuffer(gl.UNIFORM_BUFFER, this.fields);
    gl.bufferSubData(gl.UNIFORM_BUFFER, 0, this.active);
    gl.uniform1i(this.grid.u("count"), running);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    geometry(false);
    const guide = [...accents[0], 0.65, 0];
    if (ui.guideX != null)
      marks.push(
        camera.screen({ x: ui.guideX, y: 0 }).x,
        0,
        1,
        camera.h,
        ...guide,
      );
    if (ui.guideY != null)
      marks.push(
        0,
        camera.screen({ x: 0, y: ui.guideY }).y,
        camera.w,
        1,
        ...guide,
      );
    if (ui.dragId) {
      const b = space.bounds.get(ui.dragId);
      if (b) {
        const s = camera.screen({ x: b.x, y: b.y + H });
        const snapTag =
          ui.guideX != null && ui.guideY != null
            ? " · snap XY"
            : ui.guideX != null
              ? " · snap X"
              : ui.guideY != null
                ? " · snap Y"
                : "";
        names.push({
          p: { x: s.x - 11, y: s.y + 4 },
          text: `${Math.round(b.x)}, ${Math.round(b.y)}${snapTag}`,
          color: ui.guideX != null || ui.guideY != null ? colors[0] : "#46505a",
        });
        // Show distance tick to nearest neighbor along snapped axis.
        if (ui.guideX != null || ui.guideY != null) {
          let bestGap = Infinity;
          let tick: { a: Point; b: Point; label: string } | undefined;
          for (const id of space.query({
            x: b.x - 420,
            y: b.y - 420,
            w: W + 840,
            h: H + 840,
          })) {
            if (ui.selected.has(id)) continue;
            const nb = space.bounds.get(id)!;
            if (ui.guideY != null) {
              const gap =
                nb.x >= b.x + W ? nb.x - (b.x + W) : b.x >= nb.x + W ? b.x - (nb.x + W) : -1;
              if (gap > 0 && gap < bestGap && Math.abs(nb.y - b.y) < H) {
                bestGap = gap;
                const y = Math.min(b.y, nb.y) + H / 2;
                const x0 = nb.x >= b.x + W ? b.x + W : nb.x + W;
                tick = { a: { x: x0, y }, b: { x: x0 + gap, y }, label: `${Math.round(gap)} px` };
              }
            }
            if (ui.guideX != null) {
              const gap =
                nb.y >= b.y + H ? nb.y - (b.y + H) : b.y >= nb.y + H ? b.y - (nb.y + H) : -1;
              if (gap > 0 && gap < bestGap && Math.abs(nb.x - b.x) < W) {
                bestGap = gap;
                const x = Math.min(b.x, nb.x) + W / 2;
                const y0 = nb.y >= b.y + H ? b.y + H : nb.y + H;
                tick = { a: { x, y: y0 }, b: { x, y: y0 + gap }, label: `${Math.round(gap)} px` };
              }
            }
          }
          if (tick) {
            const p0 = camera.screen(tick.a),
              p1 = camera.screen(tick.b);
            if (Math.abs(p1.x - p0.x) > Math.abs(p1.y - p0.y)) {
              marks.push(p0.x, p0.y, p1.x - p0.x, 1, ...guide);
              marks.push(p0.x, p0.y - 4, 1, 9, ...guide);
              marks.push(p1.x, p0.y - 4, 1, 9, ...guide);
              names.push({ p: { x: (p0.x + p1.x) / 2 - 22, y: p0.y - 24 }, text: tick.label, color: colors[0] });
            } else {
              marks.push(p0.x, p0.y, 1, p1.y - p0.y, ...guide);
              marks.push(p0.x - 4, p0.y, 9, 1, ...guide);
              marks.push(p0.x - 4, p1.y, 9, 1, ...guide);
              names.push({ p: { x: p0.x + 2, y: (p0.y + p1.y) / 2 - 14 }, text: tick.label, color: colors[0] });
            }
          }
        }
      }
    }
    if (ui.marquee) {
      const p = camera.screen(ui.marquee);
      marks.push(
        p.x,
        p.y,
        ui.marquee.w * z,
        ui.marquee.h * z,
        ...accents[0],
        0.75,
        2,
      );
    }
    if (ui.wire?.reason) {
      const p = camera.screen(ui.wire.target);
      marks.push(p.x + 6, p.y - 1, 196, 25, 0.11, 0.05, 0.07, 1, 0);
      names.push({ p, text: ui.wire.reason, color: colors[4] });
    }
    if (marks.length) {
      use(this.overlay);
      this.overlay.upload(new Float32Array(marks));
      this.overlay.draw();
    }
    use(this.text);
    gl.bindTexture(gl.TEXTURE_2D, this.atlas.texture);
    const batch: number[] = [];
    const flush = () => {
      if (!batch.length) return;
      this.text.upload(new Float32Array(batch));
      this.text.draw();
      batch.length = 0;
    };
    let ticking = false;
    for (const i of visible) {
      if (graph.boxes.length <= 80) break;
      if (z < 0.35) {
        const b = graph.boxes[i];
        if (ui.selected.has(b.id) || graph.box_states[b.id]?.state === 6) {
          const p = camera.screen(point(b.id));
          this.atlas.label(
            batch,
            flush,
            b.name,
            p.x,
            p.y - 10,
            1,
            dpr,
            13,
            "#1b2026",
            185,
            -1,
            true,
          );
        }
        continue;
      }

      const b = graph.boxes[i],
        p = camera.screen(point(b.id)),
        a = apps.indexOf(b.app_id);
      const s = graph.box_states[b.id] ?? {},
        state = s.state || 0;
      const tag = tags[a]?.toLowerCase() ?? b.app_id;
      const cfg = b.config ?? {};
      const hint =
        a === 0
          ? cfg.review
            ? "Review"
            : cfg.title
          : a === 1
            ? cfg.columns?.map?.((c: any) => c.name || c.key || c).join("  ")
            : a === 2
              ? cfg.query
              : a === 3
                ? cfg.model
                : a === 4
                  ? cfg.filename ||
                    cfg.url?.replace?.(/^https?:\/\//, "").split("/")[0]
                  : a === 5
                    ? cfg.expression
                    : a === 6
                      ? cfg.slots?.[0]?.slot_name || cfg.slots?.[0]?.name
                      : a === 7
                        ? cfg.local_time || cfg.calendar?.time
                        : null;
      const reading = state === 5 ? readings.get(b.id) : undefined;
      const display = reading && cfg.display?.field;
      const info =
        typeof hint === "string" && hint
          ? hint
          : tag[0].toUpperCase() + tag.slice(1);
      this.atlas.label(
        batch,
        flush,
        display ? b.name : info,
        p.x + 19 * z,
        p.y + (display ? 24 : 32) * z,
        z,
        dpr,
        12,
        "#53606c",
        166,
        a,
        true,
      );
      this.atlas.label(
        batch,
        flush,
        display ? reading! : b.name,
        p.x + 19 * z,
        p.y + (display ? 56 : 61) * z,
        z,
        dpr,
        display ? 27 : 16,
        "#1b2026",
        W - 32,
        -1,
        true,
      );
      let line = labels[state] ?? "Idle",
        color = "#525f69";
      if (state === 5 && s.gen_seq != null) {
        line = `gen #${s.gen_seq} · ${s.file_count} file${s.file_count === 1 ? "" : "s"}`;
        if (s.last_duration_us) line += ` · ${duration(s.last_duration_us)}`;
        if (s.app_flags & 0x80) line += " · cache";
      } else if (state === 3) {
        line = `${s.pending_hitl || 1} pending review`;
        color = colors[2];
      } else if (state === 4) {
        line = b.app_id.startsWith("ai_") ? "Streaming" : "Running";
        color = colors[b.app_id.startsWith("ai_") ? 3 : 0];
        if (s.progress > 0) line += ` · ${Math.round(s.progress * 100)}%`;
      } else if (state === 6) color = colors[4];
      if (!b.enabled || (b.app_id === "timer" && b.config?.enabled === false))
        line = "Disabled";
      else if (
        a === 7 &&
        !(graph as any).cursor &&
        b.config?.interval_seconds &&
        (state === 0 || state === 5)
      ) {
        const n = secondsUntilTick(b.config);
        line = `next ${String(Math.floor(n / 60)).padStart(2, "0")}:${String(n % 60).padStart(2, "0")}`;
        ticking = true;
      } else if (s.draft_asset_count && state !== 5)
        line += ` · ${s.draft_asset_count} draft${s.draft_asset_count === 1 ? "" : "s"}`;
      if (reading && b.enabled) {
        line = display
          ? String(
              cfg.display.label ?? cfg.display.row_id ?? cfg.display.field,
            ) +
            (s.gen_seq ? " · #" + s.gen_seq : "") +
            (a === 6 ? " · " + String(info) : "")
          : reading;
        color = "#125f4b";
      }
      this.atlas.label(
        batch,
        flush,
        line,
        p.x + 30 * z,
        p.y + 85 * z,
        z,
        dpr,
        reading && !display ? 13 : 11.8,
        color,
        W - 40,
        -1,
        true,
      );
    }
    for (const name of names)
      this.atlas.label(
        batch,
        flush,
        name.text,
        name.p.x + 11,
        name.p.y + 11,
        1,
        dpr,
        11,
        name.color,
        186,
      );
    flush();
    const bloom = false;
    if (bloom) {
      this.target(1);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      geometry(true);
      gl.disable(gl.BLEND);
      this.blur.use();
      let last = 1;
      for (const i of [2, 3, 4, 3, 2, 1]) {
        this.target(i);
        gl.bindTexture(gl.TEXTURE_2D, this.targets[last].tex);
        gl.uniform1i(this.blur.u("up"), +(i < last));
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        last = i;
      }
    }
    gl.disable(gl.BLEND);
    this.target(-1);
    this.composite.use();
    gl.bindTexture(gl.TEXTURE_2D, this.targets[0].tex);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, this.targets[1].tex);
    gl.uniform1i(this.composite.u("bloom"), 1);
    gl.uniform1f(this.composite.u("strength"), bloom ? 0.95 : 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    return { animated: !reduced && (animated || pulsing), ticking };
  }
  destroy() {
    this.clearTargets();
    this.gl.deleteTexture(this.atlas.texture);
    this.gl.deleteBuffer(this.indices);
    this.gl.deleteBuffer(this.fields);
    for (const p of [
      this.grid,
      this.edges,
      this.nodes,
      this.text,
      this.overlay,
      this.blur,
      this.composite,
    ])
      p.destroy();
  }
}
