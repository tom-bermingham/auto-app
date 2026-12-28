import type {
  BoxHistory,
  BoxMutationResult,
  BoxNode,
  CreateBoxBody,
  CreateEdgeBody,
  CreateProjectBody,
  Edge,
  ExamplesResponse,
  HealthStatus,
  HistoryEvent,
  Inspect,
  PatchBoxBody,
  Project,
  ProjectSummary,
  Proposal,
  RunResult,
  Thread,
  ThreadDetail,
} from "./types";

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly code?: string,
  ) {
    super(message);
  }
}

async function request<T>(
  path: string,
  method = "GET",
  body?: unknown,
  signal?: AbortSignal,
): Promise<T> {
  const headers = new Headers();
  if (body !== undefined) headers.set("Content-Type", "application/json");
  const res = await fetch(`/api/v2${path}`, {
    method,
    headers,
    signal,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.status === 204) return undefined as T;
  const text = await res.text();
  let data: unknown = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      if (!res.ok) throw new ApiError(text.slice(0, 200) || res.statusText, res.status);
      throw new ApiError("Invalid JSON response", res.status);
    }
  }
  if (!res.ok) {
    const err = data as { message?: string; error?: string; code?: string } | null;
    throw new ApiError(
      err?.message || err?.error || res.statusText,
      res.status,
      err?.code || err?.error,
    );
  }
  return data as T;
}

/** True when POST .../run returned the Milestone 3 `{ run, inspect }` shape. */
export function isRunResult(v: unknown): v is RunResult {
  return (
    !!v &&
    typeof v === "object" &&
    "run" in v &&
    "inspect" in v &&
    !!(v as RunResult).run &&
    !!(v as RunResult).inspect
  );
}

/** True when PATCH/duplicate returned `{ box, inspect }`. */
export function isBoxMutationResult(v: unknown): v is BoxMutationResult {
  return (
    !!v &&
    typeof v === "object" &&
    "box" in v &&
    "inspect" in v &&
    !!(v as BoxMutationResult).box &&
    !!(v as BoxMutationResult).inspect
  );
}

export const api = {
  health: () => request<HealthStatus>("/health"),
  examples: () => request<ExamplesResponse>("/examples"),
  projects: () => request<ProjectSummary[]>("/projects"),
  createProject: (body: CreateProjectBody) =>
    request<Project>("/projects", "POST", body),
  inspect: (id: string, at?: string) =>
    request<Inspect>(
      `/projects/${id}/inspect${at ? `?at=${encodeURIComponent(at)}` : ""}`,
    ),
  createBox: (id: string, body: CreateBoxBody) =>
    request<BoxNode>(`/projects/${id}/boxes`, "POST", body),
  /** Milestone 4 returns `{ box, inspect }`; older shapes may return a bare box. */
  patchBox: (id: string, boxId: string, body: PatchBoxBody) =>
    request<BoxMutationResult | BoxNode>(`/projects/${id}/boxes/${boxId}`, "PATCH", body),
  deleteBox: (id: string, boxId: string) =>
    request<void>(`/projects/${id}/boxes/${boxId}`, "DELETE"),
  /** Milestone 3 returns `{ run, inspect }`; older shapes may return a bare box. */
  runBox: (id: string, boxId: string, body: Record<string, unknown> = { propagate: true }) =>
    request<RunResult | BoxNode>(`/projects/${id}/boxes/${boxId}/run`, "POST", body),
  /** Clone a box with upstream wires; response `{ box, inspect }`. */
  duplicateBox: (id: string, boxId: string) =>
    request<BoxMutationResult>(`/projects/${id}/boxes/${boxId}/duplicate`, "POST", {}),
  createEdge: (id: string, body: CreateEdgeBody) =>
    request<Edge>(`/projects/${id}/edges`, "POST", body),
  deleteEdge: (id: string, edgeId: string) =>
    request<void>(`/projects/${id}/edges/${edgeId}`, "DELETE"),
  history: (id: string) =>
    request<HistoryEvent[]>(`/projects/${id}/history`),
  /** Newest-first snapshots of what this individual box held. */
  boxHistory: (id: string, boxId: string, limit = 25) =>
    request<BoxHistory>(
      `/projects/${id}/boxes/${boxId}/history?limit=${encodeURIComponent(String(limit))}`,
    ),
  threads: (id: string) => request<Thread[]>(`/projects/${id}/threads`),
  createThread: (id: string, title: string) =>
    request<Thread>(`/projects/${id}/threads`, "POST", { title }),
  thread: (id: string, tid: string) =>
    request<ThreadDetail>(`/projects/${id}/threads/${tid}`),
  getProposal: (id: string, pid: string) =>
    request<Proposal>(`/projects/${id}/proposals/${pid}`),
  applyProposal: (id: string, pid: string) =>
    request<Proposal>(`/projects/${id}/proposals/${pid}/apply`, "POST", {}),
};

/** Parse one SSE block into event name + data payload. */
export function parseSseBlock(block: string): { event: string; data: string; id?: string } | null {
  let event = "message";
  let data = "";
  let id: string | undefined;
  for (const raw of block.split("\n")) {
    const line = raw.replace(/\r$/, "");
    if (!line || line.startsWith(":")) continue;
    const i = line.indexOf(":");
    const field = i < 0 ? line : line.slice(0, i);
    const value = i < 0 ? "" : line.slice(i + 1).replace(/^ /, "");
    if (field === "event") event = value;
    else if (field === "data") data += (data ? "\n" : "") + value;
    else if (field === "id") id = value;
  }
  if (!data && event === "message") return null;
  return { event, data, id };
}

/** Consume an SSE Response body, calling onFrame for each event. */
export async function readSse(
  res: Response,
  onFrame: (frame: { event: string; data: string; id?: string }) => void | boolean,
  signal?: AbortSignal,
): Promise<void> {
  if (!res.body) throw new ApiError("Missing response body", res.status);
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let buf = "";
  try {
    while (true) {
      if (signal?.aborted) break;
      const { done, value } = await reader.read();
      if (done) break;
      buf += value;
      const parts = buf.split(/\n\n/);
      buf = parts.pop() ?? "";
      for (const part of parts) {
        const frame = parseSseBlock(part);
        if (!frame) continue;
        if (onFrame(frame) === false) return;
      }
    }
    if (buf.trim()) {
      const frame = parseSseBlock(buf);
      if (frame) onFrame(frame);
    }
  } finally {
    reader.releaseLock();
  }
}

export type ProjectLiveFrame =
  | { type: "event"; event: HistoryEvent }
  | { type: "box.updated"; box: BoxNode }
  | { type: "box.created"; box: BoxNode }
  | { type: "project.updated"; inspect: Inspect }
  | { type: "run.finished"; result: RunResult };

/** Open project event stream: GET .../events?after={seq} */
export function openProjectEvents(
  projectId: string,
  after: number,
  onFrame: (frame: ProjectLiveFrame) => void,
  signal?: AbortSignal,
): Promise<void> {
  return fetch(`/api/v2/projects/${projectId}/events?after=${after}`, {
    headers: { Accept: "text/event-stream" },
    signal,
  }).then(async (res) => {
    if (!res.ok) {
      const text = await res.text();
      throw new ApiError(text.slice(0, 200) || res.statusText, res.status);
    }
    await readSse(
      res,
      (frame) => {
        try {
          if (frame.event === "event") {
            onFrame({ type: "event", event: JSON.parse(frame.data) as HistoryEvent });
          } else if (frame.event === "box.updated") {
            onFrame({ type: "box.updated", box: JSON.parse(frame.data) as BoxNode });
          } else if (frame.event === "box.created") {
            onFrame({ type: "box.created", box: JSON.parse(frame.data) as BoxNode });
          } else if (frame.event === "project.updated") {
            onFrame({
              type: "project.updated",
              inspect: JSON.parse(frame.data) as Inspect,
            });
          } else if (frame.event === "run.finished") {
            onFrame({ type: "run.finished", result: JSON.parse(frame.data) as RunResult });
          }
        } catch {
          /* ignore malformed */
        }
      },
      signal,
    );
  });
}

export type AssistantFrame =
  | { type: "turn"; id: string; role: string }
  | { type: "delta"; text: string }
  | { type: "done"; id: string; content: string; proposal?: Proposal | null }
  | { type: "proposal"; proposal: Proposal }
  | { type: "error"; message: string };

/** POST message and stream turn/delta/proposal/done/error frames. */
export async function postAssistantMessage(
  projectId: string,
  threadId: string,
  message: string,
  onFrame: (frame: AssistantFrame) => void,
  model = "openrouter/auto",
  signal?: AbortSignal,
): Promise<void> {
  const res = await fetch(
    `/api/v2/projects/${projectId}/threads/${threadId}/messages`,
    {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "text/event-stream",
      },
      body: JSON.stringify({ message, model }),
      signal,
    },
  );
  if (!res.ok) {
    const text = await res.text();
    let msg = text.slice(0, 200) || res.statusText;
    try {
      const j = JSON.parse(text) as { message?: string; error?: string };
      if (j.message) msg = j.message;
      else if (j.error) msg = j.error;
    } catch {
      /* keep */
    }
    throw new ApiError(msg, res.status);
  }
  let sawTerminal = false;
  await readSse(
    res,
    (frame) => {
      try {
        const data = JSON.parse(frame.data) as Record<string, unknown>;
        if (frame.event === "turn") {
          onFrame({
            type: "turn",
            id: String(data.id ?? ""),
            role: String(data.role ?? "assistant"),
          });
        } else if (frame.event === "delta") {
          onFrame({ type: "delta", text: String(data.text ?? "") });
        } else if (frame.event === "proposal") {
          const prop =
            (data.proposal as Proposal | undefined) ?? (data as unknown as Proposal);
          if (prop?.id) onFrame({ type: "proposal", proposal: prop });
        } else if (frame.event === "done") {
          sawTerminal = true;
          onFrame({
            type: "done",
            id: String(data.id ?? ""),
            content: String(data.content ?? ""),
            proposal: (data.proposal as Proposal | null | undefined) ?? null,
          });
          return false;
        } else if (frame.event === "error") {
          sawTerminal = true;
          onFrame({ type: "error", message: String(data.message ?? "Assistant error") });
          return false;
        }
      } catch {
        /* ignore */
      }
    },
    signal,
  );
  if (!sawTerminal && !signal?.aborted) {
    onFrame({
      type: "error",
      message: "The reply ended before it finished. Check your connection and try again.",
    });
  }
}
