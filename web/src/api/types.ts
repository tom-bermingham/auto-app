/** Types matching blood/CONTRACT.md Milestone 1. */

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

export const APP_CATALOG: { id: string; label: string; hint: string }[] = [
  { id: "asset_table", label: "Table", hint: "Named rows and values" },
  { id: "fetch_data", label: "Fetch", hint: "Read remote or fixture data" },
  { id: "transform_data", label: "Transform", hint: "Expression over inputs" },
  { id: "publish_files", label: "Publish", hint: "Stable publication slots" },
];
