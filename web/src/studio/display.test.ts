import { describe, expect, it } from "vitest";
import {
  attentionNote,
  boxSurface,
  classifyRole,
  compactCue,
  cursorSeq,
  exactView,
  execTone,
  intermediaryDetail,
  primaryReading,
  publicationLines,
  purposeOf,
  roleDetail,
} from "./display";
import type { BoxNode, Edge, Publication } from "../api/types";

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
    expect(intermediaryDetail(0.7)).toBe(0);
    expect(intermediaryDetail(1.2)).toBe(1);
    const mid = intermediaryDetail(0.95);
    expect(mid).toBeGreaterThan(0.2);
    expect(mid).toBeLessThan(0.9);
    expect(roleDetail("input", 0.5)).toBe(1);
    expect(roleDetail("output", 0.5)).toBe(1);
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
    expect(purposeOf("input_form").label).toBe("Form");
  });
});
