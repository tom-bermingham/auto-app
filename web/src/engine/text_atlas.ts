const SIZE = 2048;
const icons = [
  "M2 1H14V15H2ZM5 5H11M5 8H9M5 11H10",
  "M1 2H15V14H1ZM1 6H15M1 10H15M6 6V14",
  "M10 10L15 15M12 6.5a5.5 5.5 0 1 1-11 0a5.5 5.5 0 1 1 11 0M6.5 4V9M4 6.5H9",
  "M7 1Q7 7 1 8Q7 8 7 15Q8 8 14 8Q8 7 7 1M13 1V5M11 3H15",
  "M15 8a7 7 0 1 1-14 0a7 7 0 1 1 14 0M1 8H15M8 1Q1 8 8 15Q15 8 8 1",
  "M5 3L1 8L5 13M11 3L15 8L11 13M9 2L7 14",
  "M8 11V1L4 5M8 1L12 5M2 9V14H14V9",
  "M14 9a6 6 0 1 1-12 0a6 6 0 1 1 12 0M8 9V5M6 1H10M12 4L14 2",
];
type Tile = { x: number; y: number; w: number; h: number };
type Shelf = {
  y: number;
  x: number;
  h: number;
  last: number;
  keys: Set<string>;
};

// Cache whole labels so text stays one instance per line, including app icons.
export class Atlas {
  texture: WebGLTexture;
  private ctx = document.createElement("canvas").getContext("2d")!;
  private cache = new Map<string, { tile: Tile; shelf: Shelf }>();
  private shelves: Shelf[] = [];
  private bottom = 0;
  private tick = 0;
  private gl: WebGL2RenderingContext;
  constructor(gl: WebGL2RenderingContext) {
    this.gl = gl;
    this.texture = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, this.texture);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, SIZE, SIZE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  }
  private reserve(w: number, h: number, flush: () => void) {
    let row = this.shelves.find(
      (s) => s.h >= h && s.h < h + 16 && s.x + w <= SIZE,
    );
    if (row) return row;
    const height = Math.ceil(h / 16) * 16;
    if (this.bottom + height > SIZE) {
      // Draw all pending references before reusing any of their UVs.
      flush();
      for (const s of this.shelves)
        if (s.h >= h && (!row || s.last < row.last)) row = s;
      if (row) {
        row.keys.forEach((key) => this.cache.delete(key));
        row.keys.clear();
        row.x = 0;
        return row;
      }
      this.cache.clear();
      this.shelves = [];
      this.bottom = 0;
    }
    row = { x: 0, y: this.bottom, h: height, last: 0, keys: new Set<string>() };
    this.shelves.push(row);
    this.bottom += height;
    return row;
  }
  label(
    out: number[],
    flush: () => void,
    text: string,
    x: number,
    y: number,
    scale: number,
    dpr: number,
    size: number,
    color: string,
    width: number,
    icon = -1,
    sans = false,
  ) {
    const density = Math.min(8, dpr * Math.max(1, Math.ceil(scale)));
    const key = `${density}/${size}/${color}/${width}/${icon}/${sans}/${text}`;
    let entry = this.cache.get(key);
    if (!entry) {
      const c = this.ctx,
        gl = this.gl;
      const font = sans
        ? `${size > 14 ? 580 : 470} ${size}px Inter, system-ui, sans-serif`
        : `${icon < 0 ? 500 : 600} ${size}px "JetBrains Mono", "SF Mono", Menlo, monospace`;
      const pad = icon < 0 ? 0 : 39;
      c.font = font;
      let value = text;
      if (c.measureText(text).width > width - pad) {
        let l = 0,
          r = text.length;
        while (l < r) {
          const m = Math.ceil((l + r) / 2);
          if (c.measureText(text.slice(0, m) + "…").width > width - pad)
            r = m - 1;
          else l = m;
        }
        value = text.slice(0, l) + "…";
      }
      const w = Math.min(
        SIZE,
        Math.ceil((pad + c.measureText(value).width + 4) * density),
      );
      const h = Math.ceil(Math.max(icon < 0 ? 20 : 42, size + 8) * density);
      const shelf = this.reserve(w, h, flush);
      c.canvas.width = w;
      c.canvas.height = h;
      c.scale(density, density);
      c.font = font;
      c.textBaseline = "middle";
      c.fillStyle = color;
      c.fillText(value, 2 + pad, h / density / 2 + 0.5);
      if (icon >= 0) {
        c.translate(17, h / density / 2);
        c.beginPath();
        if (icon === 7) c.arc(0, 0, 15, 0, Math.PI * 2);
        else c.roundRect(-14, -14, 28, 28, icon === 1 ? 4 : 10);
        const g = c.createLinearGradient(-3, -14, 4, 14);
        g.addColorStop(0, "#fff");
        g.addColorStop(1, icon === 3 ? "#d6dde9" : "#edf0f3");
        c.shadowColor = "#27354344";
        c.shadowBlur = 3 * density;
        c.shadowOffsetY = 2 * density;
        c.fillStyle = g;
        c.fill();
        c.shadowColor = "transparent";
        c.strokeStyle = "#fff";
        c.lineWidth = 0.7;
        c.stroke();
        c.strokeStyle = "#263743";
        if (icon === 7) {
          for (let i = 0; i < 60; i++) {
            c.rotate(Math.PI / 30);
            c.beginPath();
            c.moveTo(0, -13);
            c.lineTo(0, i % 5 === 0 ? -10 : -12);
            c.stroke();
          }
          c.strokeStyle = "#da481d";
          c.lineWidth = 1;
          c.beginPath();
          c.moveTo(0, 0);
          c.lineTo(5, -6);
          c.stroke();
          c.strokeStyle = "#1b2026";
          c.beginPath();
          c.moveTo(0, 0);
          c.lineTo(-7, -1);
          c.stroke();
        }
        c.translate(-8, -8);

        c.lineWidth = 1.3;
        c.lineJoin = c.lineCap = "round";
        if (icon !== 7) c.stroke(new Path2D(icons[icon]));
      }
      const tile = { x: shelf.x, y: shelf.y, w, h };
      gl.bindTexture(gl.TEXTURE_2D, this.texture);
      gl.texSubImage2D(
        gl.TEXTURE_2D,
        0,
        tile.x,
        tile.y,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        c.canvas,
      );
      entry = { tile, shelf };
      shelf.keys.add(key);
      shelf.x += w;
      this.cache.set(key, entry);
    }
    entry.shelf.last = ++this.tick;
    const t = entry.tile;
    out.push(
      x - 2 * scale,
      y - ((0.5 * t.h) / density) * scale,
      (t.w / density) * scale,
      (t.h / density) * scale,
      t.x / SIZE,
      t.y / SIZE,
      t.w / SIZE,
      t.h / SIZE,
    );
  }
}
