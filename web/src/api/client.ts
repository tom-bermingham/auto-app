import type {
  BoxNode,
  CreateBoxBody,
  CreateEdgeBody,
  CreateProjectBody,
  Edge,
  HistoryEvent,
  Inspect,
  PatchBoxBody,
  Project,
  ProjectSummary,
  Thread,
  ThreadDetail,
} from "./types";

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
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
    const err = data as { message?: string; error?: string } | null;
    throw new ApiError(err?.message || err?.error || res.statusText, res.status);
  }
  return data as T;
}

export const api = {
  health: () => request<{ ok: boolean }>("/health"),
  projects: () => request<ProjectSummary[]>("/projects"),
  createProject: (body: CreateProjectBody) =>
    request<Project>("/projects", "POST", body),
  inspect: (id: string, at?: string) =>
    request<Inspect>(
      `/projects/${id}/inspect${at ? `?at=${encodeURIComponent(at)}` : ""}`,
    ),
  createBox: (id: string, body: CreateBoxBody) =>
    request<BoxNode>(`/projects/${id}/boxes`, "POST", body),
  patchBox: (id: string, boxId: string, body: PatchBoxBody) =>
    request<BoxNode>(`/projects/${id}/boxes/${boxId}`, "PATCH", body),
  deleteBox: (id: string, boxId: string) =>
    request<void>(`/projects/${id}/boxes/${boxId}`, "DELETE"),
  runBox: (id: string, boxId: string) =>
    request<BoxNode>(`/projects/${id}/boxes/${boxId}/run`, "POST", {}),
  createEdge: (id: string, body: CreateEdgeBody) =>
    request<Edge>(`/projects/${id}/edges`, "POST", body),
  deleteEdge: (id: string, edgeId: string) =>
    request<void>(`/projects/${id}/edges/${edgeId}`, "DELETE"),
  history: (id: string) =>
    request<HistoryEvent[]>(`/projects/${id}/history`),
  threads: (id: string) => request<Thread[]>(`/projects/${id}/threads`),
  createThread: (id: string, title: string) =>
    request<Thread>(`/projects/${id}/threads`, "POST", { title }),
  thread: (id: string, tid: string) =>
    request<ThreadDetail>(`/projects/${id}/threads/${tid}`),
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

/** Open project event stream: GET .../events?after={seq} */
export function openProjectEvents(
  projectId: string,
  after: number,
  onEvent: (ev: HistoryEvent) => void,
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
        if (frame.event !== "event") return;
        try {
          onEvent(JSON.parse(frame.data) as HistoryEvent);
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
  | { type: "done"; id: string; content: string }
  | { type: "error"; message: string };

/** POST message and stream turn/delta/done/error frames. */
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
      const j = JSON.parse(text) as { message?: string };
      if (j.message) msg = j.message;
    } catch {
      /* keep */
    }
    throw new ApiError(msg, res.status);
  }
  await readSse(
    res,
    (frame) => {
      try {
        const data = JSON.parse(frame.data) as Record<string, string>;
        if (frame.event === "turn") {
          onFrame({ type: "turn", id: data.id, role: data.role });
        } else if (frame.event === "delta") {
          onFrame({ type: "delta", text: data.text ?? "" });
        } else if (frame.event === "done") {
          onFrame({ type: "done", id: data.id, content: data.content ?? "" });
          return false;
        } else if (frame.event === "error") {
          onFrame({ type: "error", message: data.message ?? "Assistant error" });
          return false;
        }
      } catch {
        /* ignore */
      }
    },
    signal,
  );
}
