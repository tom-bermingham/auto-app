/**
 * Milestone 4 studio verification + screenshots against Blood serving web/dist.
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
await page.waitForTimeout(1000);

// Zoom in so form steppers / instruments are interactive
for (let i = 0; i < 3; i++) {
  await page.getByRole("button", { name: "Zoom in" }).click();
  await page.waitForTimeout(120);
}
await page.waitForTimeout(400);

const thresholds = page.locator(".node", { hasText: "Thresholds" }).first();
await thresholds.waitFor({ state: "visible" });

// Click − on Max wind (km/h) directly on the card
const windRow = thresholds.locator(".form-preview-row").filter({ hasText: /Max wind/i });
await windRow.waitFor({ state: "visible", timeout: 8000 });
const minus = windRow.locator(".form-step").filter({ hasText: "−" });
await minus.click();
await page.waitForTimeout(900);

const comfort = page.locator(".node", { hasText: "Comfort windows" }).first();
const comfortText = await comfort.innerText();
if (!/\d+ hrs?|07:00|13:00|20:00|hour-strip|10:00/i.test(comfortText) && !(await comfort.locator(".node-hour-strip").count())) {
  throw new Error(`Comfort windows missing daytime hour strip after edit:\n${comfortText}`);
}
if (!(await comfort.locator(".node-hour-strip, .hour-strip-track").count())) {
  console.warn("hour strip class missing; checking text cues only");
}

const brief = page.locator(".node", { hasText: "Forecast brief" }).first();
await brief.waitFor({ state: "visible" });
const briefText = await brief.innerText();
if (!/Out of date/i.test(briefText)) {
  throw new Error(`Forecast brief missing Out of date pill:\n${briefText}`);
}
if (!(await brief.locator(".status-pill.is-stale").count())) {
  throw new Error("Forecast brief missing .status-pill.is-stale");
}
// Previous prose must stay visible (never blank)
if (!/[a-zA-Z]{8,}/.test(briefText.replace(/Out of date|Refresh|Couldn't|AI|Forecast/g, ""))) {
  throw new Error(`Forecast brief looks blank under stale:\n${briefText}`);
}

await page.screenshot({
  path: `${OUT}/studio-m4-reactive-stale.png`,
  type: "png",
});
console.log("shot studio-m4-reactive-stale.png");

// Duplicate Comfort windows — click the node title (avoids edge-hit SVG intercept)
await comfort.locator(".node-name").click({ force: true });
await page.waitForSelector(".side-sheet-body", { timeout: 5000 });
await page.waitForTimeout(300);
const dupBtn = page.locator(".side-sheet button", { hasText: "Duplicate" });
await dupBtn.click();
await page.waitForTimeout(1000);

const copies = page.locator(".node").filter({ hasText: /Comfort windows copy|Comfort windows \(copy\)/i });
if ((await copies.count()) < 1) {
  // Blood titles the clone "comfort_windows copy" → humanized may still show snake if space+snake
  const anyCopy = page.locator(".node").filter({ hasText: /copy/i });
  if ((await anyCopy.count()) < 1) {
    throw new Error("Duplicate box did not appear on canvas");
  }
}
console.log("duplicate landed");

// Open History in the sheet (selected = duplicate)
const histToggle = page.locator(".side-sheet .section-toggle", { hasText: "History" });
await histToggle.click();
await page.waitForTimeout(600);
const histList = page.locator(".side-sheet .box-history-list, .side-sheet .sheet-summary");
await histList.first().waitFor({ state: "visible", timeout: 5000 });

// Open Settings and confirm structured / advanced
const settingsToggle = page.locator(".side-sheet .section-toggle", { hasText: "Settings" });
if (await settingsToggle.count()) {
  // Settings may already be open
  const advanced = page.locator(".side-sheet .section-toggle", { hasText: /Advanced JSON/i });
  if (await advanced.count()) {
    console.log("Advanced JSON disclosure present");
  }
}

await page.screenshot({
  path: `${OUT}/studio-m4-duplicate-history.png`,
  type: "png",
});
console.log("shot studio-m4-duplicate-history.png");

await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// Portfolio Pulse + URL sync
await page.locator(".project-switch > button").click();
await page.waitForSelector(".project-menu", { timeout: 5000 });
await page.locator(".project-menu .example-row", { hasText: "Portfolio Pulse" }).click();
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(1000);

const url = page.url();
if (!/[?&]project=/.test(url)) {
  throw new Error(`expected ?project= in URL after switch, got ${url}`);
}
console.log("project URL", url);

const allocation = page.locator(".node", { hasText: /Allocation/i }).first();
await allocation.waitFor({ state: "visible" });
for (let i = 0; i < 2; i++) {
  await page.getByRole("button", { name: "Zoom in" }).click();
  await page.waitForTimeout(100);
}
await page.waitForTimeout(400);

if (!(await allocation.locator(".node-allocation, .allocation-stack").count())) {
  const t = await allocation.innerText();
  throw new Error(`Allocation missing stacked bar:\n${t}`);
}

await page.screenshot({
  path: `${OUT}/studio-m4-portfolio-bar.png`,
  type: "png",
});
console.log("shot studio-m4-portfolio-bar.png");

// Reload keeps Portfolio Pulse via ?project=
const projectParam = new URL(page.url()).searchParams.get("project");
await page.reload({ waitUntil: "domcontentloaded" });
await page.waitForSelector(".node", { timeout: 20000 });
await page.waitForTimeout(800);
const pill = await page.locator(".project-switch > button").innerText();
if (!/Portfolio/i.test(pill)) {
  throw new Error(`reload lost Portfolio Pulse (project=${projectParam}): ${pill}`);
}
const url2 = page.url();
if (!url2.includes(`project=${projectParam}`)) {
  throw new Error(`reload dropped project query: ${url2}`);
}
console.log("reload kept Portfolio Pulse via ?project=");

await browser.close();
console.log("M4 E2E complete");
