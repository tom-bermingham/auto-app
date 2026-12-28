import {
  Camera,
  clamp,
  H,
  input,
  rect,
  Spatial,
  W,
  type Point,
} from "./spatial";
import { Interaction } from "./buffers";
import type { Emit } from "./protocol";

type Delegate = {
  canvas: HTMLCanvasElement;
  space: Spatial;
  camera: Camera;
  ui: Interaction;
  locked?: boolean;
  emit: Emit;
  fit(): void;
  zoom(n: number): void;
  command(cmd: any): void;
  dirty(): void;
  presence(p?: Point): void;
  run(id: string): void;
};
type Gesture = {
  kind: "pan" | "box" | "wire" | "marquee";
  id: string;
  pointer: number;
  start: Point;
  screen: Point;
  origins: Map<string, Point>;
  moved: boolean;
  previous: Set<string>;
  again?: boolean;
};

export class Controller {
  private d: Delegate;
  private abort = new AbortController();
  private gesture?: Gesture;
  private spaceDown = false;
  private pointers = new Map<number, Point>();
  private lastSend = -Infinity;
  private lastScreen?: Point;
  private restore: () => void;

  constructor(d: Delegate) {
    this.d = d;
    const c = d.canvas,
      options = { signal: this.abort.signal };
    const old = [
      c.style.cursor,
      c.style.touchAction,
      c.getAttribute("tabindex"),
    ];
    this.restore = () => {
      c.style.cursor = old[0] ?? "";
      c.style.touchAction = old[1] ?? "";
      if (old[2] === null) c.removeAttribute("tabindex");
      else c.setAttribute("tabindex", old[2]);
    };
    c.tabIndex = 0;
    c.style.touchAction = "none";
    c.addEventListener("pointerdown", this.down, options);
    c.addEventListener("pointermove", this.move, options);
    c.addEventListener("pointerup", this.up, options);
    c.addEventListener("pointercancel", this.cancel, options);
    c.addEventListener("dblclick", this.dblclick, options);
    c.addEventListener(
      "lostpointercapture",
      (e) => {
        if (this.pointers.has(e.pointerId)) this.cancel();
      },
      options,
    );
    c.addEventListener(
      "pointerleave",
      () => {
        if (!this.gesture && d.ui.hover.id) {
          d.ui.hover = { id: "", part: "" };
          d.emit("hover", d.ui.hover);
          d.dirty();
        }
      },
      options,
    );
    c.addEventListener(
      "wheel",
      (e) => {
        if (e.cancelable) e.preventDefault();
        e.stopPropagation();
        if (this.gesture) return;
        const cam = d.camera;
        if (
          !e.ctrlKey &&
          !e.metaKey &&
          e.deltaMode === 0 &&
          (e.deltaX || Math.abs(e.deltaY) < 40 || e.shiftKey)
        ) {
          cam.stop();
          cam.x = cam.tx += (e.shiftKey ? e.deltaY : e.deltaX) / cam.z;
          if (!e.shiftKey) cam.y = cam.ty += e.deltaY / cam.z;
        } else {
          cam.zoom(
            Math.exp(
              clamp(
                -e.deltaY * (e.ctrlKey ? 0.012 : e.deltaMode ? 0.08 : 0.0025),
                -1,
                1,
              ),
            ),
            this.point(e),
          );
        }
        d.dirty();
      },
      { ...options, passive: false },
    );
    window.addEventListener("keydown", this.key, options);
    window.addEventListener(
      "keyup",
      (e) => {
        if (e.code === "Space") this.spaceDown = false;
      },
      options,
    );
    window.addEventListener("blur", this.cancel, options);
  }
  private point(e: MouseEvent) {
    const r = this.d.canvas.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  }
  private radius() {
    return clamp(12 / this.d.camera.z, 9, 25);
  }
  select(id: string | null, extend = false) {
    const { ui } = this.d;
    ui.edge = "";
    if (!extend) ui.selected.clear();
    if (id) {
      if (extend && ui.selected.has(id)) ui.selected.delete(id);
      else ui.selected.add(id);
    }
    this.selection();
  }
  private selection() {
    this.d.emit("select", [...this.d.ui.selected].at(-1) ?? null);
    this.d.presence();
    this.d.dirty();
  }
  private down = (e: PointerEvent) => {
    if (e.button > 1) return;
    const { canvas, camera, space, ui } = this.d;
    if (this.gesture?.pointer === -1) this.cancel();
    canvas.focus({ preventScroll: true });
    canvas.setPointerCapture(e.pointerId);
    camera.stop();
    const screen = this.point(e),
      start = camera.world(screen);
    this.pointers.set(e.pointerId, screen);
    if (this.pointers.size > 1) {
      this.finish(false);
      return;
    }
    const { id, part } = space.hit(start, this.radius());
    const g: Gesture = {
      id,
      screen,
      start,
      pointer: e.pointerId,
      kind: "pan",
      moved: false,
      origins: new Map(),
      previous: new Set(e.shiftKey ? ui.selected : []),
    };
    if (
      this.spaceDown ||
      e.button === 1 ||
      (!part && e.pointerType === "touch")
    )
      canvas.style.cursor = "grabbing";
    else if (this.d.locked && part && part !== "edge") {
      this.select(id);
      return;
    } else if (part === "output") {
      g.kind = "wire";
      ui.wire = { id, target: start };
    } else if (part === "edge") {
      this.select(null);
      ui.edge = id;
      this.d.emit("edge", id);
      return;
    } else if (part === "run") {
      this.d.run(id);
      return;
    } else if (id) {
      g.again = !e.shiftKey && ui.selected.size === 1 && ui.selected.has(id);
      if (!ui.selected.has(id) || e.shiftKey) this.select(id, e.shiftKey);
      if (!ui.selected.has(id)) return;
      g.kind = "box";
      ui.selected.forEach((key) => {
        const b = space.bounds.get(key);
        if (b) g.origins.set(key, { x: b.x, y: b.y });
      });
    } else {
      g.kind = "marquee";
      if (!e.shiftKey) this.select(null);
    }
    this.gesture = g;
    this.d.dirty();
  };
  private pinch(id: number, p: Point) {
    const old = this.pointers.get(id)!;
    this.pointers.set(id, p);
    const other = [...this.pointers].find(([i]) => i !== id)?.[1];
    if (!other) return;
    const camera = this.d.camera;
    const a = camera.world({
      x: (old.x + other.x) / 2,
      y: (old.y + other.y) / 2,
    });
    const distance = (s: Point) =>
      Math.max(1, Math.hypot(s.x - other.x, s.y - other.y));
    camera.z = clamp((camera.z * distance(p)) / distance(old), 0.08, 4);
    const b = camera.world({ x: (p.x + other.x) / 2, y: (p.y + other.y) / 2 });
    camera.x += a.x - b.x;
    camera.y += a.y - b.y;
    camera.stop();
    this.d.dirty();
  }
  private drag(g: Gesture, p: Point, noSnap: boolean) {
    const { ui, camera, space } = this.d;
    const a = g.origins.get(g.id)!;
    let dx = p.x - g.start.x,
      dy = p.y - g.start.y;
    const x = a.x + dx,
      y = a.y + dy;
    let sx = 8 / camera.z,
      sy = sx;
    ui.guideX = ui.guideY = undefined;
    if (!noSnap)
      for (const id of space.query({
        x: x - 420,
        y: y - 420,
        w: W + 840,
        h: H + 840,
      })) {
        if (g.origins.has(id)) continue;
        const b = space.bounds.get(id)!;
        for (const offset of [-W, 0, W]) {
          const error = b.x + offset - x;
          if (Math.abs(error) < Math.abs(sx)) {
            sx = error;
            ui.guideX = b.x + (offset === 0 ? W / 2 : Math.max(offset, 0));
          }
        }
        for (const offset of [-H, 0, H]) {
          const error = b.y + offset - y;
          if (Math.abs(error) < Math.abs(sy)) {
            sy = error;
            ui.guideY = b.y + (offset === 0 ? H / 2 : Math.max(offset, 0));
          }
        }
      }
    if (ui.guideX != null) dx += sx;
    if (ui.guideY != null) dy += sy;
    ui.dragId = g.id;
    for (const [id, b] of g.origins)
      if (space.boxes.has(id)) space.move(id, { x: b.x + dx, y: b.y + dy });
  }
  private wire(g: Gesture, p: Point) {
    const { space, ui, camera } = this.d;
    const radius = clamp(26 / camera.z, 12, 46);
    ui.wire = { id: g.id, target: p };
    for (const id of space.query({
      x: p.x - radius,
      y: p.y - radius,
      w: radius * 2,
      h: radius * 2,
    })) {
      const target = input(space.bounds.get(id)!);
      if (Math.hypot(target.x - p.x, target.y - p.y) > radius) continue;
      const cmd = space.link(g.id, id);
      ui.wire = {
        id: g.id,
        target,
        snap: id,
        reason: typeof cmd === "string" ? cmd : undefined,
      };
      break;
    }
  }
  private dblclick = (e: MouseEvent) => {
    if (this.d.locked) return;
    const screen = this.point(e);
    const p = this.d.camera.world(screen);
    const hit = this.d.space.hit(p, this.radius());
    if (hit.id) return;
    this.d.emit("add", {
      mode: "canvas",
      x: p.x - W / 2,
      y: p.y - H / 2,
      screen: { x: e.clientX, y: e.clientY },
    });
  };
  private move = (e: PointerEvent) => {
    const { camera, space, canvas, ui } = this.d,
      g = this.gesture;
    const screen = this.point(e);
    this.lastScreen = screen;
    if (this.pointers.has(e.pointerId)) {
      if (this.pointers.size >= 2) {
        this.pinch(e.pointerId, screen);
        return;
      }
      this.pointers.set(e.pointerId, screen);
    }
    const p = camera.world(screen);
    if (g && g.pointer === e.pointerId) {
      if (Math.hypot(screen.x - g.screen.x, screen.y - g.screen.y) > 2)
        g.moved = true;
      if (g.kind === "pan") {
        camera.x += g.start.x - p.x;
        camera.y += g.start.y - p.y;
        camera.stop();
      } else if (g.kind === "box" && g.moved) this.drag(g, p, e.altKey);
      else if (g.kind === "wire") this.wire(g, p);
      else if (g.kind === "marquee" && g.moved) {
        ui.marquee = rect(g.start, p);
        ui.selected = new Set([...g.previous, ...space.query(ui.marquee)]);
      }
      this.d.dirty();
    } else {
      const hit = space.hit(p, this.radius());
      canvas.style.cursor = this.spaceDown
        ? "grab"
        : hit.part === "output"
          ? "crosshair"
          : hit.part === "box"
            ? "move"
            : hit.id
              ? "pointer"
              : "default";
      if (hit.id !== ui.hover.id || hit.part !== ui.hover.part) {
        ui.hover = hit;
        this.d.emit("hover", hit);
        this.d.dirty();
      }
    }
    if (performance.now() - this.lastSend >= 1000 / 30) {
      this.d.presence(p);
      this.lastSend = performance.now();
    }
  };
  get dragging() {
    return this.gesture?.kind === "box" && this.gesture.moved;
  }
  private finish(save: boolean) {
    const { ui, space } = this.d,
      g = this.gesture;
    if (!g) return;
    this.gesture = undefined;
    if (g.kind === "wire" && save) {
      if (ui.wire?.snap) {
        const cmd = space.link(g.id, ui.wire.snap);
        if (typeof cmd === "string") this.d.emit("error", cmd);
        else this.d.command(cmd);
      } else if (g.moved && ui.wire && !this.d.locked) {
        const rect = this.d.canvas.getBoundingClientRect();
        const s = this.d.camera.screen(ui.wire.target);
        this.d.emit("add", {
          mode: "wire",
          from: g.id,
          x: ui.wire.target.x,
          y: ui.wire.target.y - H / 2,
          target: ui.wire.target,
          screen: { x: rect.left + s.x, y: rect.top + s.y },
        });
      }
    }
    if (g.kind === "box" && g.moved) {
      if (save) {
        const moves = [...g.origins.keys()]
          .filter((id) => space.boxes.has(id))
          .map((id) => {
            const { x, y } = space.bounds.get(id)!;
            return { box_id: id, x, y };
          });
        if (moves.length) this.d.command({ op: "move_boxes", moves });
      } else
        g.origins.forEach((p, id) => {
          if (space.boxes.has(id)) space.move(id, p);
        });
    }
    if (g.kind === "marquee" && g.moved) {
      if (!save) ui.selected = g.previous;
      this.selection();
    }
    ui.wire = ui.marquee = ui.guideX = ui.guideY = ui.dragId = undefined;
    this.d.canvas.style.cursor = "default";
    this.d.presence();
    this.d.dirty();
  }
  private up = (e: PointerEvent) => {
    if (this.gesture?.pointer === e.pointerId) {
      this.move(e);
      const g = this.gesture;
      this.finish(true);
      if (g?.again && !g.moved) this.d.emit("expand", g.id);
    }
    this.pointers.delete(e.pointerId);
  };
  cancel = () => {
    this.pointers.clear();
    this.spaceDown = false;
    this.finish(false);
  };
  private key = (e: KeyboardEvent) => {
    if (
      e.defaultPrevented ||
      e.altKey ||
      (e.target instanceof HTMLElement &&
        (e.target.isContentEditable ||
          e.target.closest("input,textarea,select,button,[role=dialog]")))
    )
      return;
    const { ui, camera, space, canvas } = this.d,
      key = e.key.toLowerCase(),
      mod = e.metaKey || e.ctrlKey;
    const id = [...ui.selected].at(-1);
    if (key === "escape") {
      if (this.gesture) this.cancel();
      else this.select(null);
    } else if (key === " ") {
      this.spaceDown = true;
    } else if (mod && key === "z")
      this.d.command({ op: e.shiftKey ? "redo" : "undo" });
    else if (mod && key === "a" && e.target === canvas) {
      ui.selected = new Set(space.boxes.keys());
      this.selection();
    } else if (id && ((!mod && key === "r") || (mod && key === "enter"))) {
      if (!e.repeat) this.d.run(id);
    } else if (mod) return;
    else if (key === "enter" && this.gesture?.pointer === -1) this.finish(true);
    else if (key === "w" && id && !this.gesture && !this.d.locked) {
      const start = space.bounds.get(id)!;
      this.gesture = {
        kind: "wire",
        id,
        pointer: -1,
        start,
        screen: camera.screen(start),
        origins: new Map(),
        moved: false,
        previous: new Set(),
      };
      this.keyboardTarget(1);
    } else if (key === "enter" && id) this.d.emit("open", id);
    else if (key === "f" || key === "0") this.d.fit();
    else if (key === "/" && !this.d.locked) {
      const rect = canvas.getBoundingClientRect();
      const s = this.lastScreen ?? { x: camera.w / 2, y: camera.h / 2 };
      const p = camera.world(s);
      this.d.emit("add", {
        mode: "canvas",
        x: p.x - W / 2,
        y: p.y - H / 2,
        screen: { x: rect.left + s.x, y: rect.top + s.y },
      });
    } else if (key === "+" || key === "=" || key === "-")
      this.d.zoom(key === "-" ? 0.8 : 1.25);
    else if (key === "delete" || key === "backspace") {
      if (ui.edge) this.d.command({ op: "delete_edge", edge_id: ui.edge });
      else
        for (const box_id of ui.selected)
          this.d.command({ op: "delete_box", box_id });
    } else if (key.startsWith("arrow")) {
      const step = key === "arrowleft" || key === "arrowup" ? -1 : 1;
      if (this.gesture?.pointer === -1) {
        this.keyboardTarget(step);
        e.preventDefault();
        return;
      }
      const keys = [...space.boxes.keys()];
      if (!keys.length) return;
      const n = id ? keys.indexOf(id) + step : 0;
      const next = keys[(n + keys.length) % keys.length],
        b = space.bounds.get(next)!;
      this.select(next);
      camera.stop();
      camera.tx = b.x + W / 2;
      camera.ty = b.y + H / 2;
    } else return;
    e.preventDefault();
  };
  private keyboardTarget(step: number) {
    const { space, ui, camera } = this.d,
      g = this.gesture!;
    const keys = [...space.boxes.keys()];
    const n = keys.indexOf(ui.wire?.snap ?? g.id);
    const id = keys[(n + step + keys.length) % keys.length];
    const target = input(space.bounds.get(id)!);
    const cmd = space.link(g.id, id);
    ui.wire = {
      id: g.id,
      target,
      snap: id,
      reason: typeof cmd === "string" ? cmd : undefined,
    };
    camera.stop();
    camera.tx = target.x + W / 2;
    camera.ty = target.y;
    this.d.presence();
    this.d.dirty();
  }
  destroy() {
    this.abort.abort();
    this.restore();
  }
}
