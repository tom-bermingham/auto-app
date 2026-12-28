import { describe, expect, it } from "vitest";
import { parseSseBlock } from "./client";

describe("parseSseBlock", () => {
  it("parses event frames with id", () => {
    const frame = parseSseBlock(
      'event: event\nid: 3\ndata: {"seq":3,"cursor":"main@3"}',
    );
    expect(frame).toEqual({
      event: "event",
      id: "3",
      data: '{"seq":3,"cursor":"main@3"}',
    });
  });

  it("joins multiline data", () => {
    const frame = parseSseBlock("event: delta\ndata: hello\ndata: world");
    expect(frame?.event).toBe("delta");
    expect(frame?.data).toBe("hello\nworld");
  });

  it("ignores comment-only blocks", () => {
    expect(parseSseBlock(": keep-alive")).toBeNull();
  });
});
