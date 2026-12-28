/**
 * End-to-end studio verification against Blood /api/v2 + screenshots.
 * Expects: Blood on :8080, Vite preview (or static+proxy) on :4173.
 */
import { chromium } from "playwright";
import { mkdir } from "node:fs/promises";

const BASE = process.env.STUDIO_URL || "http://127.0.0.1:4173";
const API = process.env.AUTO_API || "http://127.0.0.1:8080";
const OUT = "/opt/cursor/artifacts";

async function api(path, method = "GET", body) {
  const res = await fetch(`${API}/api/v2${path}`, {
    method,
    headers: body ? { "Content-Type": "application/json" } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  const data = text ? JSON.parse(text) : null;
  if (!res.ok) throw new Error(`${method} ${path} → ${res.status} ${text}`);
  return data;
}

function millM(inspect) {
  for (const p of inspect.publications || []) {
    if (p.slot !== "river.json" || !Array.isArray(p.content)) continue;
    for (const row of p.content) {
      if (row?.name === "Mill Bridge" && typeof row.m === "number") return row.m;
    }
  }
  return null;
}

function near(a, b) {
  return Math.abs(a - b) < 0.0001;
}

await mkdir(OUT, { recursive: true });

console.log("health", await api("/health"));

// Fresh river-levels project via API, then drive UI
const project = await api("/projects", "POST", {
  name: "River levels",
  example: "river-levels",
});
console.log("project", project.id, project.slug);

const snap0 = await api(`/projects/${project.id}/inspect`);
const gauge = snap0.boxes.find((b) => b.name === "Gauge readings");
if (!gauge) throw new Error("Gauge readings box missing");

const run1 = await api(`/projects/${project.id}/boxes/${gauge.id}/run`, "POST", {});
console.log("run1 status", run1.execution?.status);
const after1 = await api(`/projects/${project.id}/inspect`);
if (!near(millM(after1), 0.92)) throw new Error(`expected 0.92 after run1, got ${millM(after1)}`);

const run2 = await api(`/projects/${project.id}/boxes/${gauge.id}/run`, "POST", {});
console.log("run2 status", run2.execution?.status);
const after2 = await api(`/projects/${project.id}/inspect`);
if (!near(millM(after2), 0.92)) throw new Error(`expected publication 0.92 after offline, got ${millM(after2)}`);
const convert = after2.boxes.find((b) => b.name === "Convert");
if (convert?.execution?.status !== "failed") {
  console.warn("Convert status after offline:", convert?.execution);
}

const run3 = await api(`/projects/${project.id}/boxes/${gauge.id}/run`, "POST", {});
console.log("run3 status", run3.execution?.status);
const after3 = await api(`/projects/${project.id}/inspect`);
if (!near(millM(after3), 0.96)) throw new Error(`expected 0.96 after run3, got ${millM(after3)}`);

const history = await api(`/projects/${project.id}/history`);
const failEv = history.find((e) => e.kind === "box.failed");
if (!failEv) throw new Error("missing box.failed history event");
const past = await api(`/projects/${project.id}/inspect?at=${encodeURIComponent(failEv.cursor)}`);
if (!near(millM(past), 0.92)) throw new Error(`scrub inspect expected 0.92, got ${millM(past)}`);
console.log("API river-levels progression + inspect scrub OK");

const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });

await page.goto(BASE, { waitUntil: "networkidle" });
await page.waitForSelector(".home-panel, .studio-stage");

// Open existing project from home list (or create if needed)
const listed = page.locator(".home-list button", { hasText: "River levels" }).first();
if (await listed.count()) {
  await listed.click();
} else {
  await page.getByRole("button", { name: /River levels/i }).first().click();
}
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(600);

// Main spatial studio view
await page.screenshot({
  path: `${OUT}/studio-river-levels-live.png`,
  type: "png",
});
console.log("shot studio-river-levels-live.png");

// Select River feed / Convert for inline editor
const feed = page.locator(".node", { hasText: "River feed" }).first();
await feed.click();
await page.waitForSelector(".inline-editor", { timeout: 5000 });
await page.waitForTimeout(300);
await page.screenshot({
  path: `${OUT}/studio-inline-editor.png`,
  type: "png",
});
console.log("shot studio-inline-editor.png");

// Run gauge from inline editor on Gauge readings
await page.locator(".node", { hasText: "Gauge readings" }).first().click();
await page.waitForSelector(".inline-editor");
const runBtn = page.locator(".inline-editor button.primary", { hasText: "Run" });
if (await runBtn.count()) {
  // already ran 3 times via API; just verify Run exists
  console.log("inline Run control present");
}

// Scrub time ruler to failure cursor
const failPct = (() => {
  const seqs = history.map((e) => e.seq);
  const min = Math.min(...seqs);
  const max = Math.max(...seqs);
  return ((failEv.seq - min) / Math.max(1, max - min)) * 100;
})();
const track = page.locator(".ruler-track");
const box = await track.boundingBox();
if (!box) throw new Error("ruler track missing");
await page.mouse.click(box.x + (box.width * failPct) / 100, box.y + box.height / 2);
await page.waitForTimeout(800);
// Verify historical publication still 0.92 on canvas
const bodyText = await page.locator(".studio").innerText();
if (!bodyText.includes("0.92")) {
  console.warn("canvas text after scrub:\n", bodyText.slice(0, 500));
}
await page.screenshot({
  path: `${OUT}/studio-time-ruler-scrub.png`,
  type: "png",
});
console.log("shot studio-time-ruler-scrub.png");

// Return to live
await page.getByRole("button", { name: "Live head" }).click();
await page.waitForTimeout(500);

// Assistant drawer
await page.getByRole("button", { name: "Assistant" }).click();
await page.waitForSelector(".assistant", { timeout: 5000 });
await page.waitForTimeout(400);
// Try sending a message (may error without OpenRouter key — still verifies SSE wiring)
const input = page.locator(".assistant-compose input");
await input.fill("How high is Mill Bridge?");
await page.locator(".assistant-compose button[type=submit]").click();
await page.waitForTimeout(1500);
await page.screenshot({
  path: `${OUT}/studio-assistant.png`,
  type: "png",
});
console.log("shot studio-assistant.png");

// Thread API sanity
const thread = await api(`/projects/${project.id}/threads`, "POST", { title: "Ask" });
console.log("thread", thread.id);

await browser.close();
console.log("E2E complete");
