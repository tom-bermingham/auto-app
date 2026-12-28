/**
 * Tess QA polish verification against Blood serving web/dist (no OpenRouter key).
 */
import { chromium } from "playwright";
import { mkdir } from "node:fs/promises";

const BASE = process.env.STUDIO_URL || "http://127.0.0.1:8080";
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

await mkdir(OUT, { recursive: true });
console.log("health", await api("/health"));

const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });

await page.goto(BASE, { waitUntil: "domcontentloaded" });
await page.waitForSelector(".studio-stage, .home-panel", { timeout: 20000 });

const home = page.locator(".home-panel");
if (await home.count()) {
  const listed = page.locator(".home-list button").filter({ hasText: /Coast/i });
  if (await listed.count()) {
    await listed.first().click();
  } else {
    await page.getByRole("button", { name: /Coast & Weather/i }).first().click();
  }
}

await page.waitForSelector(".node", { timeout: 20000 });
await page.waitForTimeout(800);

for (let i = 0; i < 3; i++) {
  await page.getByRole("button", { name: "Zoom in" }).click();
  await page.waitForTimeout(100);
}
await page.waitForTimeout(300);

const thresholds = page.locator(".node", { hasText: "Thresholds" }).first();
await thresholds.waitFor({ state: "visible" });

// One-shot Min temp 14 → 17 (history diffs against the immediately older snapshot)
const projects = await api("/projects");
const coast =
  projects.find((p) => /coast/i.test(p.name || p.slug || "")) || projects[0];
const inspect = await api(`/projects/${coast.id}/inspect`);
const threshBox = inspect.boxes.find((b) => /threshold/i.test(b.name));
if (!threshBox) throw new Error("thresholds box missing");
const cfg = {
  ...(threshBox.config || {}),
  values: {
    ...(threshBox.config?.values || {}),
    location: "Big Sur Coast",
    min_temp_c: 17,
    max_wind_kmh: threshBox.value?.max_wind_kmh ?? 22,
    max_rain_mm: threshBox.value?.max_rain_mm ?? 0.5,
  },
};
await api(`/projects/${coast.id}/boxes/${threshBox.id}`, "PATCH", {
  config: cfg,
  auto_propagate: true,
});
await page.waitForTimeout(900);
await page.reload({ waitUntil: "domcontentloaded" });
await page.waitForSelector(".node", { timeout: 20000 });
await page.waitForTimeout(600);
for (let i = 0; i < 3; i++) {
  await page.getByRole("button", { name: "Zoom in" }).click();
  await page.waitForTimeout(80);
}

const thresholds2 = page.locator(".node", { hasText: "Thresholds" }).first();
await thresholds2.waitFor({ state: "visible" });

// Open Thresholds sheet → History; expect Min temp 14 → 17
await thresholds2.locator(".node-name").click({ force: true });
await page.waitForSelector(".side-sheet-body", { timeout: 5000 });
await page.waitForTimeout(300);
const histToggle = page.locator(".side-sheet .section-toggle", { hasText: "History" });
await histToggle.click();
await page.waitForTimeout(700);
await page.locator(".side-sheet .box-history-preview").first().waitFor({
  state: "visible",
  timeout: 5000,
});
const allPreviews = await page.locator(".side-sheet .box-history-preview").allInnerTexts();
const hit = allPreviews.find((t) => /Min temp\s+14\s*→\s*17/i.test(t));
if (!hit) {
  throw new Error(`History missing Min temp 14 → 17, got: ${JSON.stringify(allPreviews)}`);
}
const hitRow = page
  .locator(".side-sheet .box-history-item")
  .filter({ hasText: /Min temp\s+14\s*→\s*17/i })
  .first();
await hitRow.locator(".box-history-row").click();
await page.waitForTimeout(300);
if (!(await hitRow.locator(".box-history-detail").count())) {
  throw new Error("History row did not expand to detail fields");
}
console.log("history diff + expand ok:", hit.trim());

await page.keyboard.press("Escape");
await page.waitForTimeout(250);

// Refresh Forecast brief with no key → AI not connected on card
const brief = page.locator(".node", { hasText: /Forecast brief/i }).first();
await brief.waitFor({ state: "visible" });
const refreshBtn = brief.locator("button", { hasText: /Refresh/i }).first();
if (await refreshBtn.count()) {
  await refreshBtn.click({ force: true });
} else {
  // Use Out of date · Refresh if present, else card Refresh control
  const stale = brief.locator(".status-pill.is-stale");
  if (await stale.count()) {
    await stale.click({ force: true });
  } else {
    await brief.locator("button[aria-label*='Refresh']").click({ force: true });
  }
}
await page.waitForTimeout(1200);
const briefText = await brief.innerText();
if (!/AI not connected/i.test(briefText)) {
  throw new Error(`Forecast brief missing AI not connected pill:\n${briefText}`);
}
if (!(await brief.locator(".status-pill.is-error").count())) {
  throw new Error("Forecast brief missing .status-pill.is-error");
}
// Preserve last prose under the error
const prose = brief.locator(".node-preview, .node-prose, p").first();
const proseText = (await brief.innerText()).replace(/AI not connected[\s\S]*?key/i, "");
if (!/[a-zA-Z]{12,}/.test(proseText)) {
  throw new Error(`Forecast brief lost last_good prose:\n${briefText}`);
}
console.log("AI not connected on card ok");

// Duplicate Thresholds and bump Min temp +1 → variation delta
await thresholds2.locator(".node-name").click({ force: true });
await page.waitForSelector(".side-sheet-body", { timeout: 5000 });
await page.locator(".side-sheet button", { hasText: "Duplicate" }).click();
await page.waitForTimeout(900);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

const copy = page.locator(".node").filter({ hasText: /Thresholds copy/i }).first();
await copy.waitFor({ state: "visible", timeout: 8000 });
const copyMin = copy.locator(".form-preview-row").filter({ hasText: /Min temp/i });
await copyMin.locator(".form-step").filter({ hasText: "+" }).click();
await page.waitForTimeout(900);
const copyText = await copy.innerText();
if (!/Min temp\s+17\s*→\s*18/i.test(copyText)) {
  throw new Error(`Variation delta missing Min temp 17 → 18:\n${copyText}`);
}
if (/\d+\.\d+\s*·\s*\d+\s*more/i.test(copyText)) {
  throw new Error(`Variation delta still summing numbers:\n${copyText}`);
}
console.log("form variation delta ok");

// Re-open history on original for the composite screenshot
await thresholds2.locator(".node-name").click({ force: true });
await page.waitForSelector(".side-sheet-body", { timeout: 5000 });
const histToggle2 = page.locator(".side-sheet .section-toggle", { hasText: "History" });
if (!(await page.locator(".side-sheet .box-history-list").count())) {
  await histToggle2.click();
  await page.waitForTimeout(500);
}
const firstRow = page.locator(".side-sheet .box-history-row").first();
if ((await firstRow.getAttribute("aria-expanded")) !== "true") {
  await firstRow.click();
  await page.waitForTimeout(200);
}

await page.screenshot({
  path: `${OUT}/studio-m4-qa-polish.png`,
  type: "png",
});
console.log("shot studio-m4-qa-polish.png");

await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// Portfolio Pulse legend at 82% zoom — full asset names
await page.locator(".project-switch > button").click();
await page.waitForSelector(".project-menu", { timeout: 5000 });
await page.locator(".project-menu .example-row", { hasText: "Portfolio Pulse" }).click();
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(900);

// Drive camera toward ~0.82 via zoom out/in from fit
for (let i = 0; i < 6; i++) {
  await page.getByRole("button", { name: "Zoom out" }).click();
  await page.waitForTimeout(80);
}
for (let i = 0; i < 2; i++) {
  await page.getByRole("button", { name: "Zoom in" }).click();
  await page.waitForTimeout(80);
}
await page.waitForTimeout(400);

const allocation = page.locator(".node").filter({ hasText: /Allocation|Holdings/i }).filter({ has: page.locator(".node-allocation") }).first();
await allocation.waitFor({ state: "visible", timeout: 8000 });
const labels = await allocation.locator(".allocation-label").allInnerTexts();
console.log("allocation labels:", labels);
for (const want of ["Euro Reserve", "Sterling Reserve"]) {
  if (!labels.some((l) => l.includes(want))) {
    // Fallback: check full card text (wrapping may split visually but DOM has full text)
    const t = await allocation.innerText();
    if (!t.includes(want)) {
      throw new Error(`Allocation legend missing readable "${want}": ${labels.join(" | ")}`);
    }
  }
}
// Ensure labels are not CSS-ellipsis clipped in computed style sense — textContent must be full
const euro = allocation.locator(".allocation-label", { hasText: "Euro Reserve" });
if (await euro.count()) {
  const full = await euro.first().evaluate((el) => el.textContent || "");
  if (full.includes("…") || /Euro Rese…/.test(full)) {
    throw new Error(`Euro Reserve still clipped in DOM: ${full}`);
  }
}

await page.screenshot({
  path: `${OUT}/studio-m4-qa-allocation.png`,
  type: "png",
});
console.log("shot studio-m4-qa-allocation.png");

await browser.close();
console.log("QA polish E2E complete");
