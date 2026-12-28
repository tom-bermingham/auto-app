import { describe, expect, it } from "vitest";
import { isBoxMutationResult, isRunResult, parseSseBlock } from "./client";
import { aiConfiguredFromHealth } from "./types";

describe("aiConfiguredFromHealth", () => {
  it("reads ai_configured / openrouter_configured", () => {
    expect(aiConfiguredFromHealth({ ok: true, ai_configured: false })).toBe(false);
    expect(aiConfiguredFromHealth({ ok: true, openrouter_configured: false })).toBe(
      false,
    );
    expect(aiConfiguredFromHealth({ ok: true, ai_configured: true })).toBe(true);
    expect(aiConfiguredFromHealth({ ok: true, openrouter_configured: true })).toBe(
      true,
    );
  });

  it("returns null when flags are absent", () => {
    expect(aiConfiguredFromHealth({ ok: true })).toBeNull();
    expect(aiConfiguredFromHealth(null)).toBeNull();
  });
});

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

  it("parses box.updated and run.finished frames", () => {
    expect(parseSseBlock('event: box.updated\ndata: {"id":"b1"}')?.event).toBe(
      "box.updated",
    );
    expect(parseSseBlock('event: run.finished\ndata: {"run":{},"inspect":{}}')?.event).toBe(
      "run.finished",
    );
  });

  it("parses proposal frames", () => {
    expect(parseSseBlock('event: proposal\ndata: {"proposal":{"id":"p1"}}')?.event).toBe(
      "proposal",
    );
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

describe("isRunResult", () => {
  it("detects Milestone 3 run envelope", () => {
    expect(
      isRunResult({
        run: { id: "b" },
        inspect: { boxes: [] },
      }),
    ).toBe(true);
    expect(isRunResult({ id: "b", name: "thresholds" })).toBe(false);
  });
});

describe("isBoxMutationResult", () => {
  it("detects Milestone 4 patch/duplicate envelope", () => {
    expect(
      isBoxMutationResult({
        box: { id: "b" },
        inspect: { boxes: [] },
      }),
    ).toBe(true);
    expect(isBoxMutationResult({ id: "b", name: "thresholds" })).toBe(false);
    expect(
      isBoxMutationResult({
        run: { id: "b" },
        inspect: { boxes: [] },
      }),
    ).toBe(false);
  });
});
