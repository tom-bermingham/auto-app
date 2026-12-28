import { describe, expect, it } from "vitest";
import {
  attentionNote,
  cursorSeq,
  execTone,
  primaryReading,
  publicationLines,
} from "./display";
import type { BoxNode, Publication } from "../api/types";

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
});
