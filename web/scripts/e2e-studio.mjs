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

const listed = page.locator(".home-list button").filter({ hasText: "River levels" });
const count = await listed.count();
if (count > 0) {
  await listed.nth(count - 1).click();
} else {
  await page.getByRole("button", { name: /River levels/i }).first().click();
}
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(800);

await page.keyboard.press("Escape");
await page.waitForTimeout(200);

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

// Stations must show real table rows (not blank)
const stations = page.locator(".node", { hasText: "Stations" }).first();
const stationsText = await stations.innerText();
if (!/North Weir/.test(stationsText) || !/103/.test(stationsText)) {
  throw new Error(`Stations missing visual table rows:\n${stationsText}`);
}
if (!(await stations.locator(".node-run").count())) {
  throw new Error("Stations missing direct Run button");
}
if (!(await stations.locator(".node-data").count())) {
  throw new Error("Stations missing Data button");
}

// Inputs/outputs prominent; Convert intermediary compact at overview zoom
const convert = page.locator(".node", { hasText: "Convert" }).first();
await convert.waitFor({ state: "visible" });
const convertCompact = await convert.evaluate((el) => el.classList.contains("is-compact"));
if (!convertCompact) {
  console.warn("Convert not compact at overview — checking zoom readout");
}
const gaugeNode = page.locator(".node", { hasText: "Gauge readings" }).first();
const gaugeRole = await gaugeNode.getAttribute("data-role");
if (gaugeRole !== "input") throw new Error(`Gauge readings role expected input, got ${gaugeRole}`);

await page.screenshot({
  path: `${OUT}/studio-data-overview.png`,
  type: "png",
});
console.log("shot studio-data-overview.png");

// Direct Run on Gauge readings from the canvas
await gaugeNode.locator(".node-run").click();
await page.waitForTimeout(900);
console.log("clicked Run on Gauge readings");

// Exact Data modal — full untruncated JSON/table
await stations.locator(".node-data").click();
await page.waitForSelector(".exact-overlay", { timeout: 5000 });
await page.waitForTimeout(300);
const exactText = await page.locator(".exact-panel").innerText();
if (!/3 items|exact view/i.test(exactText)) {
  throw new Error(`exact data missing count:\n${exactText.slice(0, 400)}`);
}
if (!/North Weir/.test(exactText) || !/Mill Bridge/.test(exactText) || !/Lock 12/.test(exactText)) {
  throw new Error(`exact data missing station rows:\n${exactText.slice(0, 400)}`);
}
await page.getByRole("button", { name: "Raw JSON" }).click();
await page.waitForTimeout(200);
const jsonText = await page.locator(".exact-json").innerText();
if (!/"103"/.test(jsonText) || !/North Weir/.test(jsonText)) {
  throw new Error(`exact JSON truncated or missing:\n${jsonText.slice(0, 400)}`);
}
await page.screenshot({
  path: `${OUT}/studio-exact-data.png`,
  type: "png",
});
console.log("shot studio-exact-data.png");
await page.locator(".exact-panel .sheet-close").click();
await page.waitForTimeout(200);

// Zoom into Convert intermediary
await page.getByRole("button", { name: "Zoom in" }).click();
await page.getByRole("button", { name: "Zoom in" }).click();
await page.getByRole("button", { name: "Zoom in" }).click();
await page.waitForTimeout(400);
// Double-click Convert to focus
await convert.dblclick();
await page.waitForTimeout(500);
const convertExpanded = await convert.evaluate((el) => !el.classList.contains("is-compact"));
const convertDetail = await convert.innerText();
if (!convertExpanded) {
  throw new Error("Convert still compact after zoom-in focus");
}
if (!/0\.\d{2} m|Centimetres|Transform/i.test(convertDetail)) {
  throw new Error(`zoomed Convert missing expanded detail:\n${convertDetail}`);
}
await page.screenshot({
  path: `${OUT}/studio-zoomed-intermediary.png`,
  type: "png",
});
console.log("shot studio-zoomed-intermediary.png");

await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// Purpose picker via +
await page.getByRole("button", { name: "New instrument" }).click();
await page.waitForSelector(".purpose-picker", { timeout: 5000 });
const picker = page.locator(".purpose-picker");
const pickerText = await picker.innerText();
for (const label of ["Table", "Fetch", "Form", "Transform", "AI", "Publish"]) {
  if (!pickerText.includes(label)) {
    throw new Error(`purpose picker missing ${label}:\n${pickerText}`);
  }
}
if (!/Choose a purpose/i.test(pickerText)) {
  throw new Error("purpose picker missing calm title");
}
await page.screenshot({
  path: `${OUT}/studio-purpose-picker.png`,
  type: "png",
});
console.log("shot studio-purpose-picker.png");

// Project pill must not show random slug
const pill = await page.locator(".project-switch > button").innerText();
if (/river-levels-[a-f0-9]+/i.test(pill)) {
  throw new Error(`project pill still shows slug: ${pill}`);
}

await browser.close();
console.log("E2E complete");
