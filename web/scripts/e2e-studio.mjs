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

const project = await api("/projects", "POST", {
  name: "River levels",
  example: "river-levels",
});
console.log("project", project.id, project.slug);

const snap0 = await api(`/projects/${project.id}/inspect`);
const gauge = snap0.boxes.find((b) => b.name === "Gauge readings");
if (!gauge) throw new Error("Gauge readings box missing");

await api(`/projects/${project.id}/boxes/${gauge.id}/run`, "POST", {});
const after1 = await api(`/projects/${project.id}/inspect`);
if (!near(millM(after1), 0.92)) throw new Error(`expected 0.92 after run1, got ${millM(after1)}`);

await api(`/projects/${project.id}/boxes/${gauge.id}/run`, "POST", {});
const after2 = await api(`/projects/${project.id}/inspect`);
if (!near(millM(after2), 0.92)) throw new Error(`expected publication 0.92 after offline, got ${millM(after2)}`);

await api(`/projects/${project.id}/boxes/${gauge.id}/run`, "POST", {});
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

// Prefer the project we just seeded (match by opening home list item for this run).
const listed = page.locator(".home-list button").filter({ hasText: "River levels" });
const count = await listed.count();
if (count > 0) {
  await listed.nth(count - 1).click();
} else {
  await page.getByRole("button", { name: /River levels/i }).first().click();
}
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(700);

// Ensure clean live canvas (no sheet)
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// Surface must not show git cursors or tech stamps
const liveBody = await page.locator(".studio").innerText();
if (/main@\d+/.test(liveBody)) {
  throw new Error(`surface still shows git cursor:\n${liveBody.slice(0, 500)}`);
}
if (/\bCURSOR\b/.test(liveBody)) {
  throw new Error("surface still shows CURSOR label");
}
if (/\b(TABLE|FETCH|TRANSFORM|PUBLISH)\b/.test(liveBody)) {
  throw new Error(`surface still shows uppercase app badges:\n${liveBody.slice(0, 500)}`);
}
if (/\bsucceeded\b/i.test(liveBody)) {
  throw new Error("healthy nodes still stamp succeeded");
}

await page.screenshot({
  path: `${OUT}/studio-organic-live.png`,
  type: "png",
});
console.log("shot studio-organic-live.png");

// Project pill must not show random slug
const pill = await page.locator(".project-switch > button").innerText();
if (/river-levels-[a-f0-9]+/i.test(pill)) {
  throw new Error(`project pill still shows slug: ${pill}`);
}
console.log("project pill:", pill.trim());

// Inline / side sheet editor beside River feed
await page.locator(".node", { hasText: "River feed" }).first().click();
await page.waitForSelector(".side-sheet", { timeout: 5000 });
await page.waitForTimeout(350);
const sheetText = await page.locator(".side-sheet").innerText();
if (/FETCH_DATA|PUBLISH_FILES|Project [a-f0-9]{8}/.test(sheetText)) {
  throw new Error(`sheet copy unclean:\n${sheetText.slice(0, 400)}`);
}
if (!/Publish/i.test(sheetText)) throw new Error("expected clean Publish label");
if (!/Settings|Output|Connections/i.test(sheetText)) {
  throw new Error(`expected calm sheet labels:\n${sheetText.slice(0, 400)}`);
}
if (!/0\.96/.test(sheetText) && !/Mill Bridge/.test(sheetText)) {
  throw new Error("expected publication content in output for publish box");
}
// Convert node must remain visible (not covered)
const convert = page.locator(".node", { hasText: "Convert" }).first();
await convert.waitFor({ state: "visible" });
await page.screenshot({
  path: `${OUT}/studio-organic-sheet.png`,
  type: "png",
});
console.log("shot studio-organic-sheet.png");

// Scrub to failure — close sheet first so DAG is fully visible
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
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
await page.waitForTimeout(900);
const rulerMeta = await page.locator(".ruler-meta .v").innerText();
console.log("ruler summary:", rulerMeta);
if (/main@\d+/.test(rulerMeta)) throw new Error(`ruler still shows git cursor: ${rulerMeta}`);
if (!/Earlier|failed|Convert/i.test(rulerMeta)) {
  throw new Error(`expected human scrub summary, got: ${rulerMeta}`);
}
// Publication should preserve 0.92 during failed scrub
const scrubBody = await page.locator(".studio-world").innerText();
if (!/0\.92/.test(scrubBody)) {
  throw new Error(`scrub view missing preserved 0.92 m:\n${scrubBody.slice(0, 400)}`);
}
await page.screenshot({
  path: `${OUT}/studio-organic-scrub.png`,
  type: "png",
});
console.log("shot studio-organic-scrub.png");

await page.getByRole("button", { name: /Return to live|Now/i }).click();
await page.waitForTimeout(400);

// Assistant sheet (exclusive — no box editor)
await page.getByRole("button", { name: "Ask" }).click();
await page.waitForSelector(".side-sheet", { timeout: 5000 });
await page.waitForTimeout(300);
if (await page.locator(".side-sheet .side-sheet-kicker", { hasText: "Publish" }).count()) {
  throw new Error("box editor still open with assistant");
}
const input = page.locator(".assistant-compose input");
await input.fill("How high is Mill Bridge?");
await page.locator(".assistant-compose button[type=submit]").click();
await page.waitForTimeout(1600);
const assist = await page.locator(".assistant-thread").innerText();
if (/enRouter/.test(assist) && !/OpenRouter/.test(assist)) {
  throw new Error(`assistant text clipped:\n${assist}`);
}
console.log("assistant thread sample:", assist.slice(0, 120));
await page.screenshot({
  path: `${OUT}/studio-organic-assistant.png`,
  type: "png",
});
console.log("shot studio-organic-assistant.png");

const thread = await api(`/projects/${project.id}/threads`, "POST", { title: "Ask" });
console.log("thread", thread.id);

await browser.close();
console.log("E2E complete");
