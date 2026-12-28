/**
 * Visual fixture for the three new shape-inferred instruments + Coast / Portfolio sanity.
 * Serves a static HTML page with studio CSS and screenshots to /opt/cursor/artifacts.
 */
import { createServer } from "node:http";
import { readFile, mkdir } from "node:fs/promises";
import { createReadStream, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB = path.resolve(__dirname, "..");
const OUT = "/opt/cursor/artifacts";
const PORT = 4177;

const cssName = (await readFile(path.join(WEB, "dist/index.html"), "utf8")).match(
  /assets\/([^"]+\.css)/,
)?.[1];
if (!cssName) throw new Error("built CSS not found — run npm run build first");

const html = `<!doctype html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <link rel="stylesheet" href="/assets/${cssName}" />
  <title>AUTO shape instruments fixture</title>
  <style>
    body { overflow: auto; padding: 28px 32px 48px; }
    .fixture-wrap {
      display: grid;
      grid-template-columns: repeat(3, 280px);
      gap: 18px 20px;
      align-items: start;
      max-width: 920px;
    }
    .fixture-wrap h1 {
      grid-column: 1 / -1;
      font-family: var(--serif);
      font-weight: 500;
      font-size: 22px;
      margin: 0 0 4px;
      letter-spacing: -0.02em;
    }
    .fixture-wrap .lede {
      grid-column: 1 / -1;
      color: var(--mute);
      font-size: 13px;
      margin: 0 0 12px;
    }
    .node {
      position: relative;
      width: var(--node-w);
      min-height: var(--node-h);
      height: auto;
      padding: 14px 14px 12px;
      background: var(--surface-solid);
      border: 1px solid var(--line);
      border-radius: var(--radius);
      box-shadow: var(--shadow-soft);
    }
    .node-head { margin-bottom: 2px; }
    .node-purpose {
      display: inline-flex;
      align-items: center;
      gap: 5px;
      font-size: 10px;
      color: var(--mute);
      text-transform: none;
      letter-spacing: 0;
    }
    .node-name {
      font-family: var(--serif);
      font-size: 16px;
      font-weight: 500;
      margin: 2px 0 8px;
      letter-spacing: -0.01em;
    }
    .node-preview { margin-top: 2px; }
  </style>
</head>
<body>
  <div class="fixture-wrap">
    <h1>Shape-inferred instruments</h1>
    <p class="lede">Bills · Bike commute · Price watch · Coast comfort strip · Portfolio allocation</p>

    <article class="node" data-fixture="bills">
      <div class="node-head"><div class="node-purpose"><span>Transform</span></div></div>
      <h2 class="node-name">Bills due soon</h2>
      <div class="node-preview">
        <div class="node-list-total">
          <div class="list-total-head">
            <span class="list-total-sum reading-value">$1,939.50</span>
            <span class="list-total-count">3 due</span>
          </div>
          <div class="list-total-rows">
            <div class="list-total-row">
              <div class="list-total-main">
                <span class="list-total-label">Rent</span>
                <span class="list-total-cue is-mute">in 2d</span>
              </div>
              <span class="list-total-amount reading-value">$1,450.00</span>
            </div>
            <div class="list-total-row">
              <div class="list-total-main">
                <span class="list-total-label">Power</span>
                <span class="list-total-cue is-ok">Today</span>
              </div>
              <span class="list-total-amount reading-value">$89.50</span>
            </div>
            <div class="list-total-row">
              <div class="list-total-main">
                <span class="list-total-label">Water</span>
                <span class="list-total-cue is-warn">Overdue</span>
              </div>
              <span class="list-total-amount reading-value">$400.00</span>
            </div>
          </div>
        </div>
      </div>
    </article>

    <article class="node" data-fixture="commute">
      <div class="node-head"><div class="node-purpose"><span>Transform</span></div></div>
      <h2 class="node-name">Bike commute check</h2>
      <div class="node-preview">
        <div class="node-hour-status">
          <div class="hour-status-summary">1 of 3 hours OK</div>
          <div class="hour-status-slots">
            <div class="hour-status-slot is-ok" title="12.1°C · 10 km/h · 0 mm">
              <span class="hour-status-dot"></span>
              <span class="hour-status-hour reading-value">08:00</span>
              <span class="hour-status-label">OK</span>
            </div>
            <div class="hour-status-slot is-bad" title="6.3°C · 32.4 km/h · 0 mm">
              <span class="hour-status-dot"></span>
              <span class="hour-status-hour reading-value">17:00</span>
              <span class="hour-status-label">Not OK</span>
            </div>
            <div class="hour-status-slot is-bad" title="5.8°C · 28 km/h · 0.4 mm">
              <span class="hour-status-dot"></span>
              <span class="hour-status-hour reading-value">18:00</span>
              <span class="hour-status-label">Not OK</span>
            </div>
          </div>
        </div>
      </div>
    </article>

    <article class="node" data-fixture="price">
      <div class="node-head"><div class="node-purpose"><span>Transform</span></div></div>
      <h2 class="node-name">Price watch</h2>
      <div class="node-preview">
        <div class="node-target-mark">
          <div class="target-mark-summary">2 of 3 at or below target</div>
          <div class="target-mark-rows">
            <div class="target-mark-row is-ok">
              <div class="target-mark-meta">
                <span class="target-mark-label">Wool coat</span>
                <span class="target-mark-values">
                  <span class="target-mark-value reading-value">$109.95</span>
                  <span class="target-mark-target">target $120.00</span>
                </span>
              </div>
              <div class="target-mark-track">
                <span class="target-mark-tick" style="left:83%"></span>
                <span class="target-mark-dot" style="left:76%"></span>
              </div>
            </div>
            <div class="target-mark-row is-bad">
              <div class="target-mark-meta">
                <span class="target-mark-label">Desk lamp</span>
                <span class="target-mark-values">
                  <span class="target-mark-value reading-value">$64.00</span>
                  <span class="target-mark-target">target $55.00</span>
                </span>
              </div>
              <div class="target-mark-track">
                <span class="target-mark-tick" style="left:72%"></span>
                <span class="target-mark-dot" style="left:83%"></span>
              </div>
            </div>
            <div class="target-mark-row is-ok">
              <div class="target-mark-meta">
                <span class="target-mark-label">Kettle</span>
                <span class="target-mark-values">
                  <span class="target-mark-value reading-value">$39.50</span>
                  <span class="target-mark-target">target $40.00</span>
                </span>
              </div>
              <div class="target-mark-track">
                <span class="target-mark-tick" style="left:83%"></span>
                <span class="target-mark-dot" style="left:82%"></span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </article>

    <article class="node" data-fixture="coast">
      <div class="node-head"><div class="node-purpose"><span>Transform</span></div></div>
      <h2 class="node-name">Comfort windows</h2>
      <div class="node-preview">
        <div class="node-hour-strip">
          <div class="hour-strip-head">
            <span class="hour-strip-window reading-value">10:00 – 16:00</span>
            <span class="hour-strip-summary">5 hrs calm</span>
          </div>
          <div class="hour-strip-track">
            ${["07","08","09","10","11","12","13","14","15","16","17","18","19","20"]
              .map((h) => {
                const lit = ["10","11","12","13","16"].includes(h);
                return `<span class="hour-cell${lit ? " is-lit" : ""}" title="${h}:00"></span>`;
              })
              .join("")}
          </div>
          <div class="hour-strip-axis">
            <span>07:00</span><span>13:00</span><span>20:00</span>
          </div>
        </div>
      </div>
    </article>

    <article class="node" data-fixture="portfolio">
      <div class="node-head"><div class="node-purpose"><span>Transform</span></div></div>
      <h2 class="node-name">Allocation</h2>
      <div class="node-preview">
        <div class="node-allocation">
          <div class="allocation-head">
            <span class="allocation-total reading-value">4 holdings · 100%</span>
          </div>
          <div class="allocation-stack">
            <span class="allocation-seg" style="width:35.4%;background:#5a7a68" title="USD Cash"></span>
            <span class="allocation-seg" style="width:18.5%;background:#8a7355" title="Euro Reserve"></span>
            <span class="allocation-seg" style="width:22.1%;background:#6a7a8a" title="Gold"></span>
            <span class="allocation-seg" style="width:24%;background:#7a6a5a" title="Equities"></span>
          </div>
          <div class="allocation-legend">
            <div class="allocation-legend-row"><span class="allocation-swatch" style="background:#5a7a68"></span><span class="allocation-label">USD Cash</span><span class="allocation-pct">35.4%</span></div>
            <div class="allocation-legend-row"><span class="allocation-swatch" style="background:#8a7355"></span><span class="allocation-label">Euro Reserve</span><span class="allocation-pct">18.5%</span></div>
            <div class="allocation-legend-row"><span class="allocation-swatch" style="background:#6a7a8a"></span><span class="allocation-label">Gold</span><span class="allocation-pct">22.1%</span></div>
            <div class="allocation-legend-row"><span class="allocation-swatch" style="background:#7a6a5a"></span><span class="allocation-label">Equities</span><span class="allocation-pct">24%</span></div>
          </div>
        </div>
      </div>
    </article>
  </div>
</body>
</html>`;

function contentType(filePath) {
  if (filePath.endsWith(".css")) return "text/css";
  if (filePath.endsWith(".woff2")) return "font/woff2";
  if (filePath.endsWith(".svg")) return "image/svg+xml";
  if (filePath.endsWith(".js")) return "text/javascript";
  return "application/octet-stream";
}

const server = createServer(async (req, res) => {
  const url = req.url || "/";
  if (url === "/" || url.startsWith("/?")) {
    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
    res.end(html);
    return;
  }
  const rel = decodeURIComponent(url.split("?")[0].replace(/^\//, ""));
  const candidates = [
    path.join(WEB, "dist", rel),
    path.join(WEB, "public", rel),
  ];
  const hit = candidates.find((p) => existsSync(p));
  if (!hit) {
    res.writeHead(404);
    res.end("missing");
    return;
  }
  res.writeHead(200, { "Content-Type": contentType(hit) });
  createReadStream(hit).pipe(res);
});

await new Promise((resolve) => server.listen(PORT, "127.0.0.1", resolve));
await mkdir(OUT, { recursive: true });

const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1100, height: 820 } });
await page.goto(`http://127.0.0.1:${PORT}/`, { waitUntil: "networkidle" });
await page.waitForTimeout(400);
const outPath = path.join(OUT, "studio-shape-instruments.png");
await page.screenshot({ path: outPath, fullPage: true });
await browser.close();
server.close();
console.log("wrote", outPath);
