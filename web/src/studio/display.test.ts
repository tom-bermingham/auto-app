import { describe, expect, it } from "vitest";
import {
  attentionNote,
  baseTitleKey,
  boxSurface,
  classifyRole,
  compactCue,
  cursorSeq,
  exactView,
  execTone,
  formFieldValues,
  historySnapshotDiff,
  historySnapshotFields,
  humanizeBoxTitle,
  humanizeEventMessage,
  humanizeFieldLabel,
  intermediaryDetail,
  isCompactZoom,
  makeSessionHistoryEntry,
  mergeBoxHistoryEntries,
  primaryContent,
  primaryReading,
  proposalPlainLanguage,
  publicationLines,
  purposeOf,
  roleDetail,
  statusErrorPill,
  variationDelta,
  ZOOM_COMPRESS,
} from "./display";
import type { BoxNode, Edge, Publication } from "../api/types";
import {
  clearSessionBoxHistory,
  getSessionBoxHistory,
  trackBoxHistoryValue,
} from "./boxHistorySession";

const box = (partial: Partial<BoxNode>): BoxNode => ({
  id: "b1",
  name: "Gauge readings",
  app_id: "fetch_data",
  pos_x: 0,
  pos_y: 0,
  config: {},
  execution: { status: "succeeded", error: "", summary: null },
  outputs: {},
  ...partial,
});

describe("display helpers", () => {
  it("parses cursor sequences", () => {
    expect(cursorSeq("main@3")).toBe(3);
    expect(cursorSeq("bad")).toBe(0);
  });

  it("maps execution tone", () => {
    expect(execTone("failed")).toBe("fail");
    expect(execTone("succeeded")).toBe("ok");
    expect(execTone("running")).toBe("run");
  });

  it("surfaces attention only on failure", () => {
    expect(attentionNote(box({}))).toBeNull();
    expect(
      attentionNote(
        box({ execution: { status: "failed", error: "Mill Bridge offline", summary: null } }),
      ),
    ).toBe("Offline");
    expect(
      attentionNote(box({ execution: { status: "failed", error: "bad number", summary: null } })),
    ).toBe("bad number");
    expect(
      attentionNote(box({ execution: { status: "failed", error: "", summary: null } })),
    ).toBe("Needs attention");
  });

  it("reads Mill Bridge publication values", () => {
    const pubs: Publication[] = [
      {
        slot: "river.json",
        box_id: "feed",
        updated_at_ms: 1,
        content: [
          { name: "North Weir", m: 0.61 },
          { name: "Mill Bridge", m: 0.92 },
        ],
      },
    ];
    const feed = box({
      id: "feed",
      name: "River feed",
      app_id: "publish_files",
      config: {
        display: { row_key: "name", row_id: "Mill Bridge", field: "m", label: "Mill Bridge" },
      },
    });
    expect(primaryReading(feed, pubs)).toEqual({ label: "Mill Bridge", value: "0.92 m" });
    const lines = publicationLines(feed, pubs);
    expect(lines[0].slot).toBe("river.json");
    expect(lines[0].lines.some((l) => l.includes("North Weir · 0.61 m"))).toBe(true);
    expect(lines[0].lines.some((l) => l.includes("Mill Bridge · 0.92 m"))).toBe(true);
  });

  it("classifies DAG roles", () => {
    const stations = box({ id: "s", name: "Stations", app_id: "asset_table" });
    const gauge = box({ id: "g", name: "Gauge readings", app_id: "fetch_data" });
    const convert = box({ id: "c", name: "Convert", app_id: "transform_data" });
    const feed = box({ id: "f", name: "River feed", app_id: "publish_files" });
    const edges: Edge[] = [
      { id: "e1", src_box_id: "s", dst_box_id: "c", alias: "names", filename: "stations.json" },
      { id: "e2", src_box_id: "g", dst_box_id: "c", alias: "levels", filename: "readings.json" },
      { id: "e3", src_box_id: "c", dst_box_id: "f", alias: "result", filename: "levels.json" },
    ];
    const pubs: Publication[] = [
      { slot: "river.json", box_id: "f", updated_at_ms: 1, content: [] },
    ];
    expect(classifyRole(stations, edges, pubs)).toBe("input");
    expect(classifyRole(gauge, edges, pubs)).toBe("input");
    expect(classifyRole(convert, edges, pubs)).toBe("intermediary");
    expect(classifyRole(feed, edges, pubs)).toBe("output");
  });

  it("smooths intermediary detail across zoom", () => {
    expect(ZOOM_COMPRESS).toBe(0.65);
    expect(intermediaryDetail(0.5)).toBe(0);
    expect(intermediaryDetail(0.64)).toBe(0);
    expect(intermediaryDetail(0.82)).toBe(1);
    expect(intermediaryDetail(1.2)).toBe(1);
    const mid = intermediaryDetail(0.7);
    expect(mid).toBeGreaterThan(0.2);
    expect(mid).toBeLessThan(0.9);
    expect(roleDetail("input", 0.5)).toBe(1);
    expect(roleDetail("output", 0.5)).toBe(1);
  });

  it("keeps full instruments at default fit zoom; compact only below 0.65", () => {
    expect(isCompactZoom(0.64)).toBe(true);
    expect(isCompactZoom(0.65)).toBe(false);
    expect(isCompactZoom(0.7)).toBe(false);
    expect(isCompactZoom(0.82)).toBe(false);
    expect(isCompactZoom(0.9)).toBe(false);
  });

  it("renders Stations as a mini table", () => {
    const stations = box({
      id: "s",
      name: "Stations",
      app_id: "asset_table",
      outputs: {
        "stations.json": {
          "103": "North Weir",
          "207": "Mill Bridge",
          "321": "Lock 12",
        },
      },
    });
    const surface = boxSurface(stations, []);
    expect(surface.kind).toBe("table");
    if (surface.kind !== "table") return;
    expect(surface.totalRows).toBe(3);
    expect(surface.rows.some((r) => r[0] === "103" && r[1] === "North Weir")).toBe(true);
    expect(surface.rows.some((r) => r[0] === "207" && r[1] === "Mill Bridge")).toBe(true);
  });

  it("renders gauge readings as level bars", () => {
    const gauge = box({
      outputs: {
        "readings.json": [
          { station: "103", cm: 61 },
          { station: "207", cm: 96 },
        ],
      },
    });
    const stations = box({
      id: "s",
      name: "Stations",
      app_id: "asset_table",
      outputs: {
        "stations.json": { "103": "North Weir", "207": "Mill Bridge" },
      },
    });
    const surface = boxSurface(gauge, [], [stations, gauge]);
    expect(surface.kind).toBe("gauges");
    if (surface.kind !== "gauges") return;
    expect(surface.items.some((i) => i.label === "Mill Bridge" && i.value === "0.96 m")).toBe(
      true,
    );
    expect(surface.items.every((i) => i.ratio > 0 && i.ratio <= 1)).toBe(true);
  });

  it("exact view keeps full untruncated rows and JSON", () => {
    const stations = box({
      name: "Stations",
      app_id: "asset_table",
      outputs: {
        "stations.json": {
          "103": "North Weir",
          "207": "Mill Bridge",
          "321": "Lock 12",
        },
      },
    });
    const view = exactView(stations, []);
    expect(view.itemCount).toBe(3);
    expect(view.table?.rows).toHaveLength(3);
    expect(view.json).toContain("North Weir");
    expect(view.json).toContain("outputs");
  });

  it("compact cue prefers a key reading", () => {
    const convert = box({
      name: "Convert",
      app_id: "transform_data",
      config: {
        display: { row_key: "name", row_id: "Mill Bridge", field: "m", label: "Mill Bridge" },
      },
      outputs: {
        "levels.json": [
          { name: "North Weir", m: 0.61 },
          { name: "Mill Bridge", m: 0.96 },
        ],
      },
    });
    const surface = boxSurface(convert, []);
    expect(compactCue(convert, [], surface)).toBe("0.96 m");
  });

  it("maps quiet purpose labels", () => {
    expect(purposeOf("asset_table").label).toBe("Table");
    expect(purposeOf("fetch_data").label).toBe("Fetch");
    expect(purposeOf("transform_data").label).toBe("Transform");
    expect(purposeOf("publish_files").label).toBe("Publish");
    expect(purposeOf("ai_prompt").label).toBe("AI");
    expect(purposeOf("ai_search").label).toBe("Search");
    expect(purposeOf("timer").label).toBe("Timer");
    expect(purposeOf("input_form").label).toBe("Form");
  });

  it("prefers value and last_good_value on error", () => {
    const hourly = box({
      name: "hourly_feed",
      value: [
        { hour: "10:00", temp_c: 15.4, wind_kmh: 14, rain_mm: 0 },
        { hour: "11:00", temp_c: 16.8, wind_kmh: 12, rain_mm: 0 },
      ],
      last_good_value: [{ hour: "09:00", temp_c: 14.1, wind_kmh: 16, rain_mm: 0 }],
    });
    expect(primaryContent(hourly, [])).toEqual(hourly.value);
    const failed = box({
      execution: { status: "error", error: "network timeout", summary: null },
      value: null,
      last_good_value: [{ hour: "09:00", temp_c: 14.1, wind_kmh: 16, rain_mm: 0 }],
      outputs: {},
    });
    expect(primaryContent(failed, [])).toEqual(failed.last_good_value);
    expect(attentionNote(failed)).toMatch(/network/i);
  });

  it("renders hourly weather as a series sparkline surface", () => {
    const feed = box({
      name: "hourly_feed",
      value: [
        { hour: "08:00", temp_c: 13.2, wind_kmh: 18, rain_mm: 0 },
        { hour: "09:00", temp_c: 14.1, wind_kmh: 16.5, rain_mm: 0 },
        { hour: "10:00", temp_c: 15.4, wind_kmh: 14, rain_mm: 0 },
      ],
    });
    const surface = boxSurface(feed, []);
    expect(surface.kind).toBe("series");
    if (surface.kind !== "series") return;
    expect(surface.points).toHaveLength(3);
    expect(surface.current).toContain("15.4");
  });

  it("renders allocation as a stacked proportional bar and headlines as links", () => {
    const alloc = box({
      name: "allocation",
      app_id: "transform_data",
      value: [
        { asset: "USD Cash", weight_pct: 35.4, value_usd: 25000 },
        { asset: "Euro Reserve", weight_pct: 18.5, value_usd: 13043 },
      ],
    });
    const surface = boxSurface(alloc, []);
    expect(surface.kind).toBe("allocation");
    if (surface.kind === "allocation") {
      expect(surface.items).toHaveLength(2);
      expect(surface.totalLabel).toMatch(/holding/i);
    }

    const picks = box({
      name: "top_picks",
      value: [
        {
          title: "Show HN: A tiny SQLite",
          points: 312,
          author: "sqlitefan",
          url: "https://news.ycombinator.com/item?id=1",
        },
      ],
    });
    const links = boxSurface(picks, []);
    expect(links.kind).toBe("links");
  });

  it("renders comfort windows as a daytime hour strip", () => {
    const comfort = box({
      name: "comfort_windows",
      app_id: "transform_data",
      value: [
        { hour: "10:00", temp_c: 15.4, wind_kmh: 14, rain_mm: 0 },
        { hour: "11:00", temp_c: 16.8, wind_kmh: 12, rain_mm: 0 },
        { hour: "12:00", temp_c: 17.6, wind_kmh: 15, rain_mm: 0.1 },
        { hour: "13:00", temp_c: 17.2, wind_kmh: 19.5, rain_mm: 0 },
        { hour: "16:00", temp_c: 14.3, wind_kmh: 20, rain_mm: 0 },
      ],
    });
    const surface = boxSurface(comfort, []);
    expect(surface.kind).toBe("hour_strip");
    if (surface.kind !== "hour_strip") return;
    expect(surface.lit).toContain("10:00");
    expect(surface.summary).toMatch(/5 hrs calm/);
    expect(surface.windowLabel).toBe("10:00 – 16:00");
  });

  it("uses neutral hour-strip copy when the title is not comfort", () => {
    const commute = box({
      name: "commute_hours",
      app_id: "transform_data",
      value: [
        { hour: "07:00", temp_c: 11.2, wind_kmh: 14, rain_mm: 0 },
        { hour: "08:00", temp_c: 12.1, wind_kmh: 12, rain_mm: 0 },
        { hour: "17:00", temp_c: 14.8, wind_kmh: 16, rain_mm: 0 },
        { hour: "18:00", temp_c: 13.9, wind_kmh: 15, rain_mm: 0 },
      ],
    });
    const surface = boxSurface(commute, []);
    expect(surface.kind).toBe("hour_strip");
    if (surface.kind !== "hour_strip") return;
    expect(surface.lit).toHaveLength(4);
    expect(surface.summary).toBe("4 hrs");
    expect(surface.summary).not.toMatch(/calm/);
  });

  it("keeps dense hourly feeds as series curves with hover pills", () => {
    const feed = box({
      name: "hourly_feed",
      app_id: "fetch_data",
      value: [
        { hour: "08:00", temp_c: 13.2, wind_kmh: 18, rain_mm: 0 },
        { hour: "09:00", temp_c: 14.1, wind_kmh: 16.5, rain_mm: 0 },
        { hour: "10:00", temp_c: 15.4, wind_kmh: 14, rain_mm: 0 },
        { hour: "11:00", temp_c: 16.8, wind_kmh: 12.2, rain_mm: 0 },
        { hour: "12:00", temp_c: 17.6, wind_kmh: 15, rain_mm: 0.1 },
        { hour: "13:00", temp_c: 17.2, wind_kmh: 19.5, rain_mm: 0 },
      ],
    });
    const surface = boxSurface(feed, []);
    expect(surface.kind).toBe("series");
    if (surface.kind !== "series") return;
    expect(surface.hoverPills?.[1]).toMatch(/09:00/);
    expect(surface.hoverPills?.[1]).toMatch(/°C/);
    expect(surface.hoverPills?.[1]).toMatch(/km\/h/);
  });

  it("phrases variation deltas for duplicate boxes", () => {
    const original = box({
      id: "c1",
      name: "comfort_windows",
      value: [
        { hour: "10:00" },
        { hour: "11:00" },
        { hour: "12:00" },
        { hour: "13:00" },
        { hour: "14:00" },
      ],
    });
    const copy = box({
      id: "c2",
      name: "comfort_windows copy",
      value: [{ hour: "10:00" }, { hour: "11:00" }, { hour: "12:00" }],
    });
    expect(baseTitleKey(copy.name)).toBe("comfort windows");
    const delta = variationDelta(copy, [original, copy], []);
    expect(delta).toMatch(/3 hrs calm/);
    expect(delta).toMatch(/2 hrs fewer/);
    expect(delta).toMatch(/Comfort windows/);
  });

  it("compares form duplicates field-by-field instead of summing numbers", () => {
    const fields = [
      { name: "location", type: "text" },
      { name: "min_temp_c", type: "number" },
      { name: "max_wind_kmh", type: "number" },
      { name: "max_rain_mm", type: "number" },
    ];
    const original = box({
      id: "t1",
      name: "thresholds",
      app_id: "input_form",
      config: { fields },
      value: {
        location: "Big Sur Coast",
        min_temp_c: 17,
        max_wind_kmh: 22,
        max_rain_mm: 0.2,
      },
    });
    const copy = box({
      id: "t2",
      name: "thresholds copy",
      app_id: "input_form",
      config: { fields },
      value: {
        location: "Big Sur Coast",
        min_temp_c: 18,
        max_wind_kmh: 22,
        max_rain_mm: 0.2,
      },
    });
    const delta = variationDelta(copy, [original, copy], []);
    expect(delta).toBe("Min temp 17 → 18");
    expect(delta).not.toMatch(/more than|fewer than|\d+\.\d+\s·/);

    const same = box({
      ...copy,
      value: { ...original.value as object },
    });
    expect(variationDelta(same, [original, same], [])).toBe("Same as Thresholds");

    const wind = box({
      ...copy,
      value: {
        location: "Big Sur Coast",
        min_temp_c: 14,
        max_wind_kmh: 18,
        max_rain_mm: 0.2,
      },
    });
    const multi = variationDelta(wind, [original, wind], []);
    expect(multi).toMatch(/Max wind 22 → 18/);
    expect(multi).toMatch(/Min temp 17 → 14/);
  });

  it("diffs history snapshots in plain English and expands to fields", () => {
    const older = {
      location: "Big Sur Coast",
      min_temp_c: 14,
      max_wind_kmh: 22,
      max_rain_mm: 0.2,
    };
    const newer = { ...older, min_temp_c: 17 };
    expect(historySnapshotDiff(newer, older)).toBe("Min temp 14 → 17");
    expect(historySnapshotDiff([1, 2, 3, 4, 5, 6], [1, 2])).toBe("2 → 6 items");
    expect(historySnapshotDiff("Fresh brief", "Old brief")).toBe("Brief updated");
    const fields = historySnapshotFields(newer);
    expect(fields.some((f) => f.label.startsWith("Min temp"))).toBe(true);
    expect(fields.find((f) => f.label.startsWith("Min temp"))?.value).toBe("17");
  });

  it("merges server history with session snapshots and dedupes by value", () => {
    const six = Array.from({ length: 6 }, (_, i) => ({ hour: `${8 + i}:00` }));
    const two = six.slice(0, 2);
    const server = [
      makeSessionHistoryEntry(two, { seq: 12, timestamp: 2_000, status: "succeeded" }),
    ];
    // Server already has the new value; session still holds the pre-recompute snapshot.
    const session = [
      makeSessionHistoryEntry(two, { seq: -1, timestamp: 1_900, status: "succeeded" }),
      makeSessionHistoryEntry(six, { seq: -2, timestamp: 1_000, status: "succeeded" }),
    ];
    const merged = mergeBoxHistoryEntries(server, session);
    expect(merged).toHaveLength(2);
    expect(merged[0].seq).toBe(12); // server row wins over session duplicate
    expect(merged[1].value).toEqual(six);
    expect(historySnapshotDiff(merged[0].value, merged[1].value)).toBe("6 → 2 items");
  });

  it("tracks reactive downstream value changes in the session history trail", () => {
    clearSessionBoxHistory();
    const boxId = "comfort-windows";
    const six = Array.from({ length: 6 }, (_, i) => ({ hour: `${8 + i}:00` }));
    const two = six.slice(0, 2);

    trackBoxHistoryValue(boxId, six, { timestamp: 1_000 });
    trackBoxHistoryValue(boxId, six, { timestamp: 1_100 }); // no-op same value
    trackBoxHistoryValue(boxId, two, { timestamp: 2_000 });

    const trail = getSessionBoxHistory(boxId);
    expect(trail).toHaveLength(2);
    expect(historySnapshotDiff(trail[0].value, trail[1].value)).toBe("6 → 2 items");

    // Empty server history still surfaces the session trail (no dead end).
    const merged = mergeBoxHistoryEntries([], trail);
    expect(merged).toHaveLength(2);
    expect(historySnapshotDiff(merged[0].value, merged[1].value)).toBe("6 → 2 items");
    clearSessionBoxHistory(boxId);
  });

  it("renders a calm AI-not-connected status pill", () => {
    const missing = box({
      execution: {
        status: "error",
        error: "OpenRouter API key not configured. Add OPENROUTER_API_KEY to your .env file and restart AUTO.",
        summary: {
          code: "ai_not_configured",
          message: "OpenRouter API key not configured. Add OPENROUTER_API_KEY to your .env file and restart AUTO.",
        },
      },
      last_good_value: "Late morning is calm on the coast.",
      value: "Late morning is calm on the coast.",
    });
    expect(statusErrorPill(missing)?.pill).toBe(
      "AI not connected · add OpenRouter key",
    );
    expect(primaryContent(missing, [])).toBe("Late morning is calm on the coast.");

    const other = box({
      execution: { status: "error", error: "network timeout", summary: null },
    });
    expect(statusErrorPill(other)?.pill).toBe("Couldn't update");
    expect(statusErrorPill(other)?.detail).toMatch(/network timeout/);
  });

  it("hides first-run error envelopes from the card body while keeping last_good on refresh fail", () => {
    const errorPayload = {
      code: "ai_not_configured",
      message:
        "OpenRouter API key not configured. Add OPENROUTER_API_KEY to your .env file and restart AUTO.",
      box: null,
      field: null,
    };

    // First run failed: value is only the error envelope, no prior last_good_value.
    const firstRun = box({
      name: "forecast_brief",
      app_id: "ai_prompt",
      execution: {
        status: "error",
        error: errorPayload.message,
        summary: { code: errorPayload.code, message: errorPayload.message },
      },
      value: errorPayload,
      last_good_value: null,
      outputs: {},
    });
    expect(statusErrorPill(firstRun)?.pill).toBe(
      "AI not connected · add OpenRouter key",
    );
    expect(primaryContent(firstRun, [])).toBeNull();
    const firstSurface = boxSurface(firstRun, []);
    expect(firstSurface.kind).toBe("empty");
    if (firstSurface.kind === "empty") {
      expect(firstSurface.hint).toBe("No data yet");
    }
    // Must not surface a misleading "Data 2" badge for { code, message }.
    expect(exactView(firstRun, []).itemCount).toBe(0);
    expect(firstSurface.kind === "table").toBe(false);

    // Refresh failed but prior good brief remains — keep rendering last_good_value.
    const withLastGood = box({
      name: "forecast_brief",
      app_id: "ai_prompt",
      execution: {
        status: "error",
        error: errorPayload.message,
        summary: { code: errorPayload.code, message: errorPayload.message },
      },
      value: errorPayload,
      last_good_value: "Late morning is calm on the coast.",
      outputs: {},
    });
    expect(statusErrorPill(withLastGood)?.pill).toBe(
      "AI not connected · add OpenRouter key",
    );
    expect(primaryContent(withLastGood, [])).toBe(
      "Late morning is calm on the coast.",
    );
    const kept = boxSurface(withLastGood, []);
    expect(kept.kind).toBe("prose");
    if (kept.kind === "prose") {
      expect(kept.text).toContain("Late morning");
    }
  });

  it("renders AI briefs as editorial prose, never raw JSON strings on the card", () => {
    const brief = box({
      name: "forecast_brief",
      app_id: "ai_prompt",
      value:
        "Late morning into early afternoon is the calm window on the Big Sur coast.",
    });
    const surface = boxSurface(brief, []);
    expect(surface.kind).toBe("prose");
    if (surface.kind !== "prose") return;
    expect(surface.text).toContain("Big Sur");
    expect(surface.text.startsWith("{")).toBe(false);
  });

  it("reads input_form field values for Run payloads", () => {
    const form = box({
      name: "thresholds",
      app_id: "input_form",
      config: {
        fields: [
          { name: "location", type: "text" },
          { name: "min_temp_c", type: "number" },
        ],
      },
      value: { location: "Big Sur Coast", min_temp_c: 14 },
    });
    expect(formFieldValues(form)).toEqual({
      location: "Big Sur Coast",
      min_temp_c: 14,
    });
    const surface = boxSurface(form, []);
    expect(surface.kind).toBe("form");
  });

  it("phrases proposals in plain language", () => {
    expect(
      proposalPlainLanguage("add_box", { name: "Intake", app_id: "input_form" }),
    ).toBe('Add form “Intake”');
    expect(proposalPlainLanguage("add_edge", {})).toBe("Connect boxes");
  });

  it("humanizes snake_case box titles while preserving intentional copy", () => {
    expect(humanizeBoxTitle("hourly_feed")).toBe("Hourly feed");
    expect(humanizeBoxTitle("comfort_windows")).toBe("Comfort windows");
    expect(humanizeBoxTitle("forecast_brief")).toBe("Forecast brief");
    expect(humanizeBoxTitle("live_quotes")).toBe("Live quotes");
    expect(humanizeBoxTitle("pulse_brief")).toBe("Pulse brief");
    expect(humanizeBoxTitle("hn_feed")).toBe("HN feed");
    expect(humanizeBoxTitle("top_picks")).toBe("Top picks");
    expect(humanizeBoxTitle("editorial_folio")).toBe("Editorial folio");
    expect(humanizeBoxTitle("thresholds")).toBe("Thresholds");
    expect(humanizeBoxTitle("holdings")).toBe("Holdings");
    expect(humanizeBoxTitle("Coast Weather")).toBe("Coast Weather");
    expect(humanizeBoxTitle("My Custom Box")).toBe("My Custom Box");
    expect(humanizeBoxTitle("HourlyFeed")).toBe("HourlyFeed");
    expect(humanizeBoxTitle("comfort_windows copy")).toBe("Comfort windows copy");
    expect(humanizeBoxTitle("Comfort windows (copy)")).toBe("Comfort windows copy");
    expect(humanizeBoxTitle("thresholds copy copy")).toBe("Thresholds copy 2");
    expect(humanizeBoxTitle("Thresholds copy 2")).toBe("Thresholds copy 2");
  });

  it("humanizes input_form field labels with clean units", () => {
    expect(humanizeFieldLabel("location")).toBe("Location");
    expect(humanizeFieldLabel("min_temp_c")).toBe("Min temp (°C)");
    expect(humanizeFieldLabel("max_wind_kmh")).toBe("Max wind (km/h)");
    expect(humanizeFieldLabel("max_rain_mm")).toBe("Max rain (mm)");
    expect(humanizeFieldLabel("weight_pct")).toBe("Share (%)");
    expect(humanizeFieldLabel("value_usd")).toBe("Value (USD)");
    expect(humanizeFieldLabel("cost_usd")).toBe("Cost (USD)");
  });

  it("humanizes seed and run history messages for the time ruler", () => {
    expect(humanizeEventMessage("Seeded coast-weather")).toBe("Started Coast & Weather");
    expect(humanizeEventMessage("Seeded portfolio-pulse")).toBe("Started Portfolio Pulse");
    expect(humanizeEventMessage("Seeded culture-radar")).toBe(
      "Started Reading & Culture Radar",
    );
    expect(humanizeEventMessage("Ran hourly_feed")).toBe("Hourly feed updated");
    expect(humanizeEventMessage("Ran thresholds")).toBe("Thresholds updated");
  });

  it("uses a humanized title in Exact Data while keeping raw keys in JSON", () => {
    const view = exactView(
      box({
        name: "hourly_feed",
        value: [{ hour: "10:00", temp_c: 15.4 }],
      }),
      [],
    );
    expect(view.title).toBe("Hourly feed");
    expect(view.json).toContain("temp_c");
    expect(view.json).not.toContain("Hourly feed");
  });

  it("infers headline metrics from scalars and aggregate envelopes", () => {
    const scalar = boxSurface(
      box({ name: "open_bills_total", value: 1894.5 }),
      [],
    );
    expect(scalar.kind).toBe("metric");
    if (scalar.kind === "metric") {
      expect(scalar.headline).toBe("$1,894.50");
      expect(scalar.subtitle).toMatch(/Open bills total|Total/i);
    }

    const aggregate = boxSurface(
      box({
        name: "Bills due soon",
        value: [{ total: 1894.5, count: 2 }],
      }),
      [],
    );
    expect(aggregate.kind).toBe("metric");
    if (aggregate.kind === "metric") {
      expect(aggregate.headline).toBe("$1,894.50");
      expect(aggregate.subtitle).toBe("2 items");
    }

    const sumAmount = boxSurface(
      box({ name: "spend", value: { sum_amount: 1894.5 } }),
      [],
    );
    expect(sumAmount.kind).toBe("metric");
    if (sumAmount.kind === "metric") {
      expect(sumAmount.headline).toBe("$1,894.50");
    }
  });

  it("infers headline total + compact list for bill-like money rows", () => {
    const bills = box({
      name: "Bills due soon",
      app_id: "transform_data",
      value: [
        { name: "Rent", amount: 1450, days_until: 2 },
        { name: "Power", amount: 89.5, days_until: 0 },
        { name: "Water", amount: 400, days_until: -1 },
      ],
    });
    const surface = boxSurface(bills, []);
    expect(surface.kind).toBe("list_total");
    if (surface.kind !== "list_total") return;
    expect(surface.total).toBe("$1,939.50");
    expect(surface.countLabel).toMatch(/3 due/);
    expect(surface.rows).toHaveLength(3);
    expect(surface.rows[0].label).toBe("Rent");
    expect(surface.rows[0].cue).toBe("in 2d");
    expect(surface.rows[1].cue).toBe("Today");
    expect(surface.rows[2].cue).toBe("Overdue");
    expect(surface.rows[2].cueTone).toBe("warn");
  });

  it("keeps list_total for a single filtered bill row (and metric for pure aggregates)", () => {
    const one = box({
      name: "due_soon",
      app_id: "transform_data",
      value: [{ name: "Electric", amount: 94.5, due: "2027-01-03" }],
    });
    const surface = boxSurface(one, []);
    expect(surface.kind).toBe("list_total");
    if (surface.kind !== "list_total") return;
    expect(surface.total).toBe("$94.50");
    expect(surface.countLabel).toBe("1 due");
    expect(surface.rows).toHaveLength(1);
    expect(surface.rows[0].label).toBe("Electric");
    expect(surface.rows[0].amount).toBe("$94.50");

    // Pure aggregate envelope (no label column) still infers metric.
    const aggregate = boxSurface(
      box({
        name: "open_total",
        value: [{ total: 94.5, count: 1 }],
      }),
      [],
    );
    expect(aggregate.kind).toBe("metric");
    if (aggregate.kind === "metric") {
      expect(aggregate.headline).toBe("$94.50");
      expect(aggregate.subtitle).toBe("1 item");
    }
  });

  it("keeps empty filtered bills as list_total using upstream label+amount schema", () => {
    const bills = box({
      id: "bills",
      name: "bills",
      app_id: "data_table",
      value: [
        { name: "Rent", amount: 1450, days_until: 2 },
        { name: "Electric", amount: 94.5, days_until: 12 },
        { name: "Water", amount: 400, days_until: 20 },
      ],
    });
    const dueSoon = box({
      id: "due_soon",
      name: "due_soon",
      app_id: "transform_data",
      value: [],
      outputs: {},
    });
    const edges: Edge[] = [
      {
        id: "e1",
        src_box_id: "bills",
        dst_box_id: "due_soon",
        alias: "bills",
        filename: "bills.json",
      },
    ];
    const surface = boxSurface(dueSoon, [], [bills, dueSoon], edges);
    expect(surface.kind).toBe("list_total");
    if (surface.kind !== "list_total") return;
    expect(surface.total).toBe("$0.00");
    expect(surface.countLabel).toBe("0 due");
    expect(surface.rows).toHaveLength(0);
    expect(surface.totalRows).toBe(0);
  });

  it("infers targeted hour OK / Not OK slots from small upstream hour sets", () => {
    const commute = box({
      id: "commute",
      name: "commute",
      app_id: "transform_data",
      value: [
        { hour: "08:00", temp_c: 12.1, wind_kmh: 10, rain_mm: 0 },
        { hour: "17:00", temp_c: 6.3, wind_kmh: 32.4, rain_mm: 0 },
        { hour: "18:00", temp_c: 5.8, wind_kmh: 28, rain_mm: 0.4 },
      ],
    });
    const commuteOk = box({
      id: "commute_ok",
      name: "Bike commute check",
      app_id: "transform_data",
      value: [{ hour: "08:00", temp_c: 12.1, wind_kmh: 10, rain_mm: 0 }],
    });
    const edges: Edge[] = [
      {
        id: "e1",
        src_box_id: "commute",
        dst_box_id: "commute_ok",
        alias: "hours",
        filename: "commute.json",
      },
    ];
    const surface = boxSurface(commuteOk, [], [commute, commuteOk], edges);
    expect(surface.kind).toBe("hour_status");
    if (surface.kind !== "hour_status") return;
    expect(surface.summary).toBe("1 of 3 hours OK");
    expect(surface.hours.map((h) => h.hour)).toEqual(["08:00", "17:00", "18:00"]);
    expect(surface.hours[0].ok).toBe(true);
    expect(surface.hours[1].ok).toBe(false);
    expect(surface.hours[2].ok).toBe(false);
    expect(surface.hours[1].hover).toMatch(/6\.3°C/);
    expect(surface.hours[1].hover).toMatch(/32\.4 km\/h/);
  });

  it("infers targeted hour status from explicit ok/status fields", () => {
    const check = box({
      name: "Bike commute check",
      app_id: "transform_data",
      value: [
        { hour: "08:00", ok: true, temp_c: 12.1, wind_kmh: 10, rain_mm: 0 },
        { hour: "17:00", ok: false, temp_c: 6.3, wind_kmh: 32.4, rain_mm: 0 },
        { hour: "18:00", pass: false, temp_c: 5.8, wind_kmh: 28, rain_mm: 0.4 },
      ],
    });
    const surface = boxSurface(check, []);
    expect(surface.kind).toBe("hour_status");
    if (surface.kind !== "hour_status") return;
    expect(surface.summary).toBe("1 of 3 hours OK");
    expect(surface.hours[0].ok).toBe(true);
    expect(surface.hours[1].ok).toBe(false);
    expect(surface.hours[2].ok).toBe(false);
  });

  it("infers value-vs-target mark gauges without allocation math", () => {
    const watch = box({
      name: "Price watch",
      app_id: "transform_data",
      value: [
        { name: "Wool coat", price: 109.95, target_price: 120 },
        { name: "Desk lamp", price: 64, target: 55 },
        { name: "Kettle", current_price: 39.5, limit: 40 },
        { name: "Chair", price: 220, budget: 180 },
        { name: "Mug", price: 12, goal: 15 },
      ],
    });
    const surface = boxSurface(watch, []);
    expect(surface.kind).toBe("target_mark");
    if (surface.kind !== "target_mark") return;
    expect(surface.summary).toBe("3 of 5 at or below target");
    expect(surface.items).toHaveLength(5);
    expect(surface.items[0].ok).toBe(true);
    expect(surface.items[0].valueLabel).toBe("$109.95");
    expect(surface.items[0].targetLabel).toMatch(/target \$120/);
    expect(surface.items[1].ok).toBe(false);
    expect(surface.items[0].targetRatio).toBeGreaterThan(0);
    expect(surface.items[0].valueRatio).toBeLessThan(surface.items[0].targetRatio);
  });

  it("keeps Coast comfort windows as a 14-hour strip when upstream is a full day", () => {
    const hourly = box({
      id: "hourly",
      name: "hourly_feed",
      app_id: "fetch_data",
      value: Array.from({ length: 24 }, (_, i) => ({
        hour: `${String(i).padStart(2, "0")}:00`,
        temp_c: 10 + i * 0.2,
        wind_kmh: 12,
        rain_mm: 0,
      })),
    });
    const comfort = box({
      id: "comfort",
      name: "comfort_windows",
      app_id: "transform_data",
      value: [
        { hour: "10:00", temp_c: 15.4, wind_kmh: 14, rain_mm: 0 },
        { hour: "11:00", temp_c: 16.8, wind_kmh: 12, rain_mm: 0 },
        { hour: "12:00", temp_c: 17.6, wind_kmh: 15, rain_mm: 0.1 },
        { hour: "13:00", temp_c: 17.2, wind_kmh: 19.5, rain_mm: 0 },
        { hour: "16:00", temp_c: 14.3, wind_kmh: 20, rain_mm: 0 },
      ],
    });
    const edges: Edge[] = [
      {
        id: "e1",
        src_box_id: "hourly",
        dst_box_id: "comfort",
        alias: "hours",
        filename: "hourly.json",
      },
    ];
    const surface = boxSurface(comfort, [], [hourly, comfort], edges);
    expect(surface.kind).toBe("hour_strip");
    if (surface.kind !== "hour_strip") return;
    expect(surface.lit).toContain("10:00");
    expect(surface.summary).toMatch(/5 hrs calm/);
  });

  it("keeps Portfolio Pulse allocation as a stacked proportional bar", () => {
    const alloc = box({
      name: "allocation",
      app_id: "transform_data",
      value: [
        { asset: "USD Cash", weight_pct: 35.4, value_usd: 25000 },
        { asset: "Euro Reserve", weight_pct: 18.5, value_usd: 13043 },
        { asset: "Gold", share_pct: 22.1, value_usd: 15600 },
        { asset: "Equities", pct: 24.0, value_usd: 16950 },
      ],
    });
    const surface = boxSurface(alloc, []);
    expect(surface.kind).toBe("allocation");
    if (surface.kind !== "allocation") return;
    expect(surface.items).toHaveLength(4);
    expect(surface.totalLabel).toMatch(/holding/i);
    expect(surface.items.reduce((s, it) => s + it.pct, 0)).toBeGreaterThan(90);
  });

  it("honors config.display overrides from the canonical enum", () => {
    const proseForced = boxSurface(
      box({
        name: "notes",
        config: { display: "prose" },
        value: { summary: "A short coastal brief for the afternoon." },
      }),
      [],
    );
    expect(proseForced.kind).toBe("prose");
    if (proseForced.kind === "prose") {
      expect(proseForced.text).toMatch(/coastal brief/);
    }
    expect(proseForced.displayNote).toBeUndefined();

    const metricForced = boxSurface(
      box({
        name: "rollup",
        config: { display: "metric" },
        value: [
          { name: "A", amount: 10 },
          { name: "B", amount: 5.5 },
        ],
      }),
      [],
    );
    expect(metricForced.kind).toBe("metric");
    if (metricForced.kind === "metric") {
      expect(metricForced.headline).toBe("$15.50");
    }

    const tableForced = boxSurface(
      box({
        name: "allocation",
        config: { display: "table" },
        value: [
          { asset: "USD Cash", weight_pct: 35.4 },
          { asset: "Gold", weight_pct: 22.1 },
        ],
      }),
      [],
    );
    expect(tableForced.kind).toBe("table");
    expect(tableForced.displayNote).toBeUndefined();

    const sparkForced = boxSurface(
      box({
        name: "temps",
        config: { display: "sparkline" },
        value: [
          { hour: "08:00", reading: 13.2 },
          { hour: "09:00", reading: 14.1 },
          { hour: "10:00", reading: 15.4 },
        ],
      }),
      [],
    );
    expect(sparkForced.kind).toBe("series");

    const gaugeForced = boxSurface(
      box({
        name: "watch",
        config: { display: "target_gauge" },
        value: [
          { product: "Coat", ask: 109.95, cap: 120 },
          { product: "Lamp", ask: 64, cap: 55 },
        ],
      }),
      [],
    );
    expect(gaugeForced.kind).toBe("target_mark");
    if (gaugeForced.kind === "target_mark") {
      expect(gaugeForced.items[0].label).toBe("Coat");
      expect(gaugeForced.items[0].ok).toBe(true);
      expect(gaugeForced.items[1].ok).toBe(false);
    }

    const hourForced = boxSurface(
      box({
        name: "commute",
        config: { display: "hour_status" },
        value: [
          { hour: "08:00", ok: true },
          { hour: "17:00", ok: false },
        ],
      }),
      [],
    );
    expect(hourForced.kind).toBe("hour_status");

    const listForced = boxSurface(
      box({
        name: "one bill",
        config: { display: "list_total" },
        value: [{ name: "Rent", amount: 1450, days_until: 3 }],
      }),
      [],
    );
    expect(listForced.kind).toBe("list_total");

    const allocForced = boxSurface(
      box({
        name: "mix",
        config: { display: "allocation" },
        value: [
          { asset: "Cash", weight_pct: 40 },
          { asset: "Bonds", weight_pct: 60 },
        ],
      }),
      [],
    );
    expect(allocForced.kind).toBe("allocation");
  });

  it("treats config.display auto/omitted as shape inference with no mismatch note", () => {
    const omitted = boxSurface(
      box({
        name: "Bills due soon",
        value: [
          { name: "Rent", amount: 1450 },
          { name: "Power", amount: 89.5 },
        ],
      }),
      [],
    );
    expect(omitted.kind).toBe("list_total");
    expect(omitted.displayNote).toBeUndefined();

    const auto = boxSurface(
      box({
        name: "Bills due soon",
        config: { display: "auto" },
        value: [
          { name: "Rent", amount: 1450 },
          { name: "Power", amount: 89.5 },
        ],
      }),
      [],
    );
    expect(auto.kind).toBe("list_total");
    expect(auto.displayNote).toBeUndefined();
  });

  it("shows a quiet mismatch note when config.display cannot render the data", () => {
    const mismatch = boxSurface(
      box({
        name: "brief",
        app_id: "ai_prompt",
        config: { display: "target_gauge" },
        value: "Late morning is calm on the coast.",
      }),
      [],
    );
    expect(mismatch.kind).toBe("prose");
    expect(mismatch.displayNote).toBe(
      'Display "target_gauge" needs a value and target column',
    );

    const sparkMismatch = boxSurface(
      box({
        name: "stations",
        config: { display: "sparkline" },
        value: { "103": "North Weir", "207": "Mill Bridge" },
      }),
      [],
    );
    expect(sparkMismatch.kind).toBe("table");
    expect(sparkMismatch.displayNote).toBe(
      'Display "sparkline" needs an hourly numeric series',
    );

    const proseMismatch = boxSurface(
      box({
        name: "numbers",
        config: { display: "prose" },
        value: 42,
      }),
      [],
    );
    expect(proseMismatch.kind).toBe("metric");
    expect(proseMismatch.displayNote).toBe('Display "prose" needs text');
  });
});
