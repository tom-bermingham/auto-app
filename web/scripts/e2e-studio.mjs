/**
 * End-to-end studio verification against Blood /api/v2 + screenshots.
 * Expects: Blood serving web/dist on :8080 (AUTO_WEB_DIST), no Vite proxy.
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

const catalog = await api("/examples");
if (!catalog.examples || catalog.examples.length !== 3) {
  throw new Error(`expected 3 living examples, got ${JSON.stringify(catalog)}`);
}
if (catalog.examples[0].id !== "coast-weather") {
  throw new Error(`expected coast-weather first, got ${catalog.examples[0].id}`);
}
console.log("examples catalog OK");

const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });

// Asset status helper
page.on("response", (res) => {
  const u = res.url();
  if (u.includes("/assets/") && res.status() >= 400) {
    console.warn("asset fail", res.status(), u);
  }
});

await page.goto(BASE, { waitUntil: "domcontentloaded" });
await page.waitForSelector(".studio-stage, .home-panel", { timeout: 20000 });

// Empty DB auto-seeds Coast & Weather into the studio.
// If projects already exist, open Coast from the home list (do not re-create).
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
await page.waitForTimeout(900);

const coastPill = await page.locator(".project-switch > button").innerText();
if (!/Coast/i.test(coastPill)) {
  throw new Error(`expected Coast & Weather project pill, got: ${coastPill}`);
}

const coastBody = await page.locator(".studio").innerText();
if (/main@\d+/.test(coastBody)) {
  throw new Error(`surface still shows git cursor:\n${coastBody.slice(0, 500)}`);
}
if (/\b(TABLE|FETCH|TRANSFORM|PUBLISH|FORM|TIMER)\b/.test(coastBody)) {
  throw new Error(`surface still shows uppercase app badges:\n${coastBody.slice(0, 500)}`);
}
if (/\bsucceeded\b/i.test(coastBody)) {
  throw new Error("healthy nodes still stamp succeeded");
}

// Confirm assets served from Blood binary
const assetOk = await page.evaluate(async () => {
  const links = [...document.querySelectorAll('link[rel="stylesheet"], script[src]')];
  const hrefs = links
    .map((el) => el.href || el.src)
    .filter((u) => u && u.includes("/assets/"));
  const results = await Promise.all(
    hrefs.map(async (u) => {
      const r = await fetch(u, { method: "GET" });
      return { u, status: r.status };
    }),
  );
  return results;
});
for (const a of assetOk) {
  if (a.status !== 200) throw new Error(`asset not 200: ${a.status} ${a.u}`);
}
console.log(`assets OK (${assetOk.length})`);

const hourly = page.locator(".node", { hasText: "Hourly feed" }).first();
await hourly.waitFor({ state: "visible" });
const hourlyText = await hourly.innerText();
if (!/°C|Temp|14|15|16|17/i.test(hourlyText)) {
  console.warn("Hourly feed cue may be compact; checking Exact Data instead");
}
if (!(await hourly.locator(".node-run").count())) {
  throw new Error("Hourly feed missing direct Run");
}
if (!(await hourly.locator(".node-spark, .node-series, .node-table, .reading-value").count())) {
  // series may be present via SVG
  const hasSpark = await hourly.locator("svg.node-spark").count();
  if (!hasSpark && !/°C|km\/h|rows/i.test(hourlyText)) {
    throw new Error(`Hourly feed missing series visual:\n${hourlyText}`);
  }
}

// Surface must not leak snake_case box ids or hyphenated seed slugs as UI copy.
const coastUi = await page.locator(".studio").innerText();
for (const leak of [
  "hourly_feed",
  "comfort_windows",
  "forecast_brief",
  "thresholds",
  "Seeded coast-weather",
  "coast-weather",
]) {
  if (coastUi.includes(leak)) {
    throw new Error(`UI still shows raw identifier “${leak}”:\n${coastUi.slice(0, 800)}`);
  }
}
if (!/Hourly feed|Comfort windows|Forecast brief|Thresholds/i.test(coastUi)) {
  throw new Error(`expected humanized Coast titles:\n${coastUi.slice(0, 800)}`);
}

await page.screenshot({
  path: `${OUT}/studio-m3-humanized.png`,
  type: "png",
});
console.log("shot studio-m3-humanized.png");

await page.screenshot({
  path: `${OUT}/studio-m3-coast-weather.png`,
  type: "png",
});
console.log("shot studio-m3-coast-weather.png");

// Exact Data on thresholds / forecast
const thresholds = page.locator(".node", { hasText: "Thresholds" }).first();
await thresholds.locator(".node-data").click();
await page.waitForSelector(".exact-overlay", { timeout: 5000 });
await page.waitForTimeout(250);
const exactText = await page.locator(".exact-panel").innerText();
if (!/\d+\s+items?/i.test(exactText)) {
  throw new Error(`exact data missing count:\n${exactText.slice(0, 400)}`);
}
await page.getByRole("button", { name: "Raw JSON" }).click();
await page.waitForTimeout(150);
const jsonText = await page.locator(".exact-json").innerText();
if (!/value|last_good_value|outputs/i.test(jsonText)) {
  throw new Error(`exact JSON missing value fields:\n${jsonText.slice(0, 400)}`);
}
await page.locator(".exact-panel .sheet-close").click();
await page.waitForTimeout(200);

// Open thresholds sheet, tweak form, Run
await thresholds.click();
await page.waitForSelector(".side-sheet .form-fields, .side-sheet-body", { timeout: 5000 });
await page.waitForTimeout(300);
const formInputs = page.locator(".side-sheet .form-fields input");
if ((await formInputs.count()) > 0) {
  const wind = page.locator(".side-sheet .form-fields label").filter({ hasText: /max wind/i }).locator("input");
  if (await wind.count()) {
    await wind.fill("20");
  }
  await page.locator(".side-sheet button.primary", { hasText: "Refresh" }).click();
  await page.waitForTimeout(1200);
  console.log("refreshed thresholds form with propagate");
}

await page.screenshot({
  path: `${OUT}/studio-m3-form-and-data.png`,
  type: "png",
});
console.log("shot studio-m3-form-and-data.png");

await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// Semantic zoom check
await page.getByRole("button", { name: "Zoom in" }).click();
await page.getByRole("button", { name: "Zoom in" }).click();
await page.waitForTimeout(300);
await page.getByRole("button", { name: "Zoom out" }).click();
await page.getByRole("button", { name: "Zoom out" }).click();
await page.waitForTimeout(200);

// Switch / create Portfolio Pulse via project switcher
await page.locator(".project-switch > button").click();
await page.waitForSelector(".project-menu", { timeout: 5000 });
const menuText = await page.locator(".project-menu").innerText();
for (const name of ["Coast & Weather", "Portfolio Pulse", "Reading & Culture Radar", "New blank canvas"]) {
  if (!menuText.includes(name.split(" ")[0]) && !menuText.includes(name)) {
    // allow partial; Culture Radar may be "Reading & Culture Radar"
    if (!menuText.includes("Portfolio") && name.includes("Portfolio")) {
      throw new Error(`project menu missing living examples:\n${menuText}`);
    }
    if (!menuText.includes("Culture") && name.includes("Culture")) {
      throw new Error(`project menu missing culture radar:\n${menuText}`);
    }
    if (!menuText.includes("blank") && name.includes("blank")) {
      throw new Error(`project menu missing blank canvas:\n${menuText}`);
    }
  }
}
await page.locator(".project-menu .example-row", { hasText: "Portfolio Pulse" }).click();
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(900);

const pulsePill = await page.locator(".project-switch > button").innerText();
if (!/Portfolio/i.test(pulsePill)) {
  throw new Error(`expected Portfolio Pulse, got ${pulsePill}`);
}
const holdings = page.locator(".node", { hasText: "Holdings" }).first();
await holdings.waitFor({ state: "visible" });
const holdingsText = await holdings.innerText();
if (!/USD|EUR|Cash|Reserve/i.test(holdingsText)) {
  throw new Error(`Holdings missing table rows:\n${holdingsText}`);
}

await page.screenshot({
  path: `${OUT}/studio-m3-portfolio-pulse.png`,
  type: "png",
});
console.log("shot studio-m3-portfolio-pulse.png");

// Run live_quotes / fetch_data
const quotes = page.locator(".node", { hasText: "Live quotes" }).first();
if (await quotes.count()) {
  await quotes.locator(".node-run").click();
  await page.waitForTimeout(1500);
  console.log("ran Live quotes");
}

// Culture radar
await page.locator(".project-switch > button").click();
await page.waitForSelector(".project-menu", { timeout: 5000 });
await page.locator(".project-menu .example-row", { hasText: /Culture|Reading/i }).click();
await page.waitForSelector(".node", { timeout: 15000 });
await page.waitForTimeout(900);

const radarPill = await page.locator(".project-switch > button").innerText();
if (!/Culture|Reading/i.test(radarPill)) {
  throw new Error(`expected Culture Radar, got ${radarPill}`);
}
const hn = page.locator(".node", { hasText: "HN feed" }).first();
await hn.waitFor({ state: "visible" });
const hnText = await hn.innerText();
if (!/SQLite|fog|reading|JSON|pts|Show HN/i.test(hnText)) {
  throw new Error(`HN feed missing headlines:\n${hnText}`);
}

const folio = page.locator(".node", { hasText: "Editorial folio" }).first();
if (await folio.count()) {
  const folioText = await folio.innerText();
  if (/^\s*\{/.test(folioText) || /\\n/.test(folioText)) {
    throw new Error(`editorial folio looks like raw JSON:\n${folioText.slice(0, 300)}`);
  }
}

await page.screenshot({
  path: `${OUT}/studio-m3-culture-radar.png`,
  type: "png",
});
console.log("shot studio-m3-culture-radar.png");

// Purpose picker includes Search + Timer
await page.getByRole("button", { name: "Add a box" }).click();
await page.waitForSelector(".purpose-picker", { timeout: 5000 });
const pickerText = await page.locator(".purpose-picker").innerText();
for (const label of ["Table", "Form", "Fetch", "Transform", "AI", "Search", "Timer", "Publish"]) {
  if (!pickerText.includes(label)) {
    throw new Error(`purpose picker missing ${label}:\n${pickerText}`);
  }
}
await page.keyboard.press("Escape");

await browser.close();
console.log("E2E complete");
