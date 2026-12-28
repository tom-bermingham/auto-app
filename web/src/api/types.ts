/** Types matching blood/CONTRACT.md Milestone 2. */

export type ProjectSummary = {
  id: string;
  name: string;
  slug: string;
  created_at_ms: number;
};

export type Project = ProjectSummary & {
  brief: string;
};

export type BoxExec = {
  status: string;
  error: string;
  summary: unknown;
};

export type BoxNode = {
  id: string;
  name: string;
  app_id: string;
  pos_x: number;
  pos_y: number;
  config: Record<string, unknown>;
  execution: BoxExec;
  outputs: Record<string, unknown>;
};

export type Edge = {
  id: string;
  src_box_id: string;
  dst_box_id: string;
  alias: string;
  filename: string;
};

export type Publication = {
  slot: string;
  content: unknown;
  box_id: string;
  updated_at_ms: number;
};

export type Inspect = {
  project: Project;
  boxes: BoxNode[];
  edges: Edge[];
  publications: Publication[];
  cursor: string;
};

export type HistoryEvent = {
  seq: number;
  cursor: string;
  kind: string;
  box_id: string;
  message: string;
  recorded_at_ms: number;
};

export type Thread = {
  id: string;
  project_id: string;
  title: string;
  created_at_ms: number;
};

export type ThreadMessage = {
  id: string;
  thread_id: string;
  role: string;
  content: string;
  created_at_ms: number;
};

export type ThreadDetail = {
  thread: Thread;
  messages: ThreadMessage[];
};

export type CreateProjectBody = {
  name: string;
  example?: "" | "river-levels";
};

export type CreateBoxBody = {
  name: string;
  app_id: string;
  pos_x?: number;
  pos_y?: number;
  config?: Record<string, unknown>;
};

export type PatchBoxBody = {
  name?: string;
  pos_x?: number;
  pos_y?: number;
  config?: Record<string, unknown>;
};

export type CreateEdgeBody = {
  src_box_id: string;
  dst_box_id: string;
  alias: string;
  filename?: string;
};

/** Quiet human purposes — never loud uppercase tech badges. */
export type PurposeDef = {
  id: string;
  label: string;
  hint: string;
  icon: "table" | "fetch" | "transform" | "publish" | "form" | "ai" | "timer";
};

export const APP_CATALOG: PurposeDef[] = [
  { id: "asset_table", label: "Table", hint: "Named rows you keep on hand", icon: "table" },
  { id: "fetch_data", label: "Fetch", hint: "Bring in remote or sample readings", icon: "fetch" },
  { id: "input_form", label: "Form", hint: "Collect a small set of fields", icon: "form" },
  { id: "transform_data", label: "Transform", hint: "Reshape what flows through", icon: "transform" },
  { id: "ai_prompt", label: "AI", hint: "Ask a model over your inputs", icon: "ai" },
  { id: "publish_files", label: "Publish", hint: "Share a stable living result", icon: "publish" },
];

export function defaultConfigFor(appId: string): Record<string, unknown> {
  switch (appId) {
    case "transform_data":
      return { expression: "." };
    case "input_form":
      return { title: "Form", fields: [], output_filename: "input.json" };
    case "fetch_data":
      return { url: "", output_filename: "data.json" };
    case "publish_files":
      return { mode: "stable", slots: [] };
    case "ai_prompt":
      return {
        user_prompt_template: "{{inputs}}",
        system_prompt: "",
        output_filename: "reply.json",
      };
    case "ai_search":
      return { query_template: "{{inputs}}" };
    case "timer":
      return { interval_sec: 60, label: "Timer" };
    case "asset_table":
      return { rows: [] };
    default:
      return {};
  }
}
