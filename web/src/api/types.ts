/** Types matching blood/CONTRACT.md Milestone 4. */

/** Health payload — AI flags optional until Blood always ships them. */
export type HealthStatus = {
  ok: boolean;
  ai_configured?: boolean;
  openrouter_configured?: boolean;
};

/** True when health explicitly reports AI ready; false when explicitly not; null if unknown. */
export function aiConfiguredFromHealth(h: HealthStatus | null | undefined): boolean | null {
  if (!h) return null;
  if (h.ai_configured === false || h.openrouter_configured === false) return false;
  if (h.ai_configured === true || h.openrouter_configured === true) return true;
  return null;
}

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
  /** Primary current output (first output file). */
  value?: unknown;
  /** Last successful primary value — preserved across errors. */
  last_good_value?: unknown;
  /**
   * True when an upstream edit made this box out of date without refreshing.
   * value / last_good_value are strictly preserved — never blank on upstream change.
   */
  stale?: boolean;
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

export type RunResult = {
  run: BoxNode;
  inspect: Inspect;
};

/** Response for PATCH .../boxes/{box_id} and POST .../boxes/{box_id}/duplicate. */
export type BoxMutationResult = {
  box: BoxNode;
  inspect: Inspect;
};

/** One snapshot from GET .../boxes/{box_id}/history. */
export type BoxHistoryEntry = {
  seq: number;
  timestamp: number;
  status: string;
  value?: unknown;
  error?: string;
};

export type BoxHistory = {
  box_id: string;
  entries: BoxHistoryEntry[];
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

export type ExampleInfo = {
  id: string;
  name: string;
  tagline: string;
  description: string;
  box_count: number;
};

export type ExamplesResponse = {
  examples: ExampleInfo[];
};

export type Proposal = {
  id: string;
  project_id: string;
  kind: string;
  payload: Record<string, unknown>;
  status: string;
  thread_id?: string;
  message_id?: string;
  created_at_ms: number;
  applied_at_ms?: number;
};

export type ExampleId =
  | ""
  | "coast-weather"
  | "portfolio-pulse"
  | "culture-radar"
  | "river-levels"
  | "northeast";

export type CreateProjectBody = {
  name: string;
  example?: ExampleId;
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
  /** When false, skip reactive downstream propagation. Defaults to true. */
  auto_propagate?: boolean;
};

export type CreateEdgeBody = {
  src_box_id: string;
  dst_box_id: string;
  alias: string;
  filename?: string;
};

/** Quiet human purposes — never loud uppercase tech badges. */
export type PurposeIconId =
  | "table"
  | "fetch"
  | "transform"
  | "publish"
  | "form"
  | "ai"
  | "search"
  | "timer";

export type PurposeDef = {
  id: string;
  label: string;
  hint: string;
  icon: PurposeIconId;
};

/** Milestone 2/3 purposes in plain English. */
export const APP_CATALOG: PurposeDef[] = [
  { id: "asset_table", label: "Table", hint: "Named rows you keep on hand", icon: "table" },
  { id: "input_form", label: "Form", hint: "Collect a small set of fields", icon: "form" },
  { id: "fetch_data", label: "Fetch", hint: "Bring in remote or sample readings", icon: "fetch" },
  { id: "transform_data", label: "Transform", hint: "Filter, sort, or reshape what comes in", icon: "transform" },
  { id: "ai_prompt", label: "AI", hint: "Ask a model over your inputs", icon: "ai" },
  { id: "ai_search", label: "Search", hint: "Search the rows that feed this box", icon: "search" },
  { id: "timer", label: "Timer", hint: "Tick on a quiet schedule", icon: "timer" },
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
    case "data_table":
      return { rows: [] };
    default:
      return {};
  }
}

export function exampleLabel(id: ExampleId): string {
  switch (id) {
    case "coast-weather":
      return "Coast & Weather";
    case "portfolio-pulse":
      return "Portfolio Pulse";
    case "culture-radar":
      return "Reading & Culture Radar";
    case "river-levels":
      return "River levels";
    case "northeast":
      return "Northeast leases";
    default:
      return "Untitled";
  }
}
