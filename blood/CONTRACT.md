# AUTO Blood `/api/v2` contract (Milestone 4)

Blood package under `blood/`, pinned to toolchain **0.0.25**. No multi-user auth, vault crypto, capability links, or WebSockets. Projects start active. OpenRouter assistant turns stream over SSE without egress confirmation modals.

Base URL: `http://127.0.0.1:$AUTO_PORT` (default `8080`). Database: `AUTO_DB` (default `auto.db`), SQLite WAL via `sql.sqlite`.

Milestone 4 is **additive** on Milestone 3: reactive auto-propagation on box edit with `stale`, one-click duplicate, and per-box history. Design principle: *Your data and the steps that shape it live in the same place. Every box shows what it holds right now, so you change something and watch what happens.* A box must **never** go blank when an upstream box changes.

## Examples

### `GET /api/v2/examples`

```json
{
  "examples": [
    {
      "id": "coast-weather",
      "name": "Coast & Weather",
      "tagline": "Live coastal hourly weather & comfort window from Open-Meteo",
      "description": "...",
      "box_count": 4
    },
    {
      "id": "portfolio-pulse",
      "name": "Portfolio Pulse",
      "tagline": "Your holdings, live exchange rates, and each holding's share",
      "description": "...",
      "box_count": 4
    },
    {
      "id": "culture-radar",
      "name": "Reading & Culture Radar",
      "tagline": "Today's Hacker News front page, narrowed to a short reading list",
      "description": "...",
      "box_count": 3
    }
  ]
}
```

Order is fixed: **coast-weather**, **portfolio-pulse**, **culture-radar**.

## Projects

### `GET /api/v2/projects`

```json
[{ "id": "...", "name": "River levels", "slug": "river-levels", "created_at_ms": 0 }]
```

### `POST /api/v2/projects`

Request:

```json
{ "name": "Coast & Weather", "example": "coast-weather" }
```

`name` is optional when `example` is set: if `name` is omitted or empty, it defaults to the example display name (`Coast & Weather`, `Portfolio Pulse`, `Reading & Culture Radar`, `River Levels`, `Northeast`).

`example` may be:

| id | Notes |
|---|---|
| `""` | Blank project |
| `coast-weather` | thresholds → hourly_feed → comfort_windows → forecast_brief (Open-Meteo); `comfort_windows` keeps daytime hours only (`hour` in `07:00`–`20:00`) |
| `portfolio-pulse` | holdings → live_quotes → allocation → pulse_brief (Frankfurter FX) |
| `culture-radar` | hn_feed → top_picks → editorial_folio (Algolia HN) |
| `river-levels` | Backward-compatible seed alias (Stations → Gauge → Convert → River feed) |
| `northeast` | Backward-compatible seed alias (leases + weekday timer) |

Living examples (`coast-weather`, `portfolio-pulse`, `culture-radar`) seed an **initial completed run**: every box has non-empty `value`, `last_good_value`, `outputs`, and `execution.status = "succeeded"`, plus a history entry so `GET .../inspect` is rich on first open.

Response `201`: project object `{ id, name, slug, brief, created_at_ms }`.

## Inspect

### `GET /api/v2/projects/{id}/inspect`

### `GET /api/v2/projects/{id}/inspect?at=main@{seq}`

```json
{
  "project": { "id": "...", "name": "...", "slug": "...", "brief": "...", "created_at_ms": 0 },
  "boxes": [
    {
      "id": "...",
      "name": "hourly_feed",
      "app_id": "fetch_data",
      "pos_x": -160.0,
      "pos_y": 0.0,
      "config": { },
      "execution": { "status": "succeeded", "error": "", "summary": null },
      "outputs": { "hourly.json": [ ] },
      "value": [ ],
      "last_good_value": [ ],
      "stale": false
    }
  ],
  "edges": [
    { "id": "...", "src_box_id": "...", "dst_box_id": "...", "alias": "hourly", "filename": "hourly.json" }
  ],
  "publications": [],
  "cursor": "main@1"
}
```

`value` is the primary current output (first output file). `last_good_value` is the last successful primary value and is preserved when a later run errors.

`stale` is `true` when an upstream edit made this box out of date without refreshing it (external / paid tools). Existing `value` and `last_good_value` are **strictly preserved** — a box never goes blank on upstream change. After a successful `POST .../boxes/{box_id}/run` (or full project run that refreshes it), `stale` clears to `false`.

`?at=main@{seq}` returns the inspect snapshot recorded with that history event (time-ruler scrubbing).

## Boxes

### `POST /api/v2/projects/{id}/boxes`

```json
{ "name": "Tool", "app_id": "transform_data", "pos_x": 0, "pos_y": 0, "config": { "expression": "." } }
```

### `PATCH /api/v2/projects/{id}/boxes/{box_id}`

```json
{ "name": "Renamed", "pos_x": 10.0, "pos_y": 20.0, "config": { }, "auto_propagate": true }
```

All fields optional. Response `200`:

```json
{
  "box": { /* BoxNode including stale */ },
  "inspect": { /* full Inspect */ }
}
```

#### Reactive auto-propagation

When `config` changes (e.g. `input_form` values, `data_table` rows, `transform_data` rules, `ai_prompt` template):

1. If the edited box itself is local/pure (`input_form`, `data_table`, `asset_table`, `transform_data`, `publish_files`), immediately recompute its own `value` + `last_good_value` so its snapshot reflects the edit right away.
2. Walk downstream dependents in topological order:
   - **Local boxes (`transform_data`, …):** recompute in-process, update `value` + `last_good_value`, set `stale: false`, emit SSE `box.updated`.
   - **External / paid boxes (`ai_prompt`, `ai_search`, `fetch_data`, `timer`):** do **not** auto-call external APIs; set `stale: true` while **preserving** existing `value` and `last_good_value`, emit SSE `box.updated`.

Opt out with `auto_propagate: false` (body) or `?auto_propagate=false` (query) when a caller only wants to save without propagation.

**Pure position/title edits** (`pos_x` / `pos_y` / `name` only — no `config` change) **never** mark downstream boxes stale and never trigger propagation, regardless of `auto_propagate`.

### `DELETE /api/v2/projects/{id}/boxes/{box_id}`

`204` on success.

### `POST /api/v2/projects/{id}/boxes/{box_id}/run`

Optional JSON body:

```json
{ "propagate": true }
```

`propagate` defaults to `true`. When true, runs `box_id` then downstream dependents in BFS/topological order, reusing upstream values without re-running unrelated branches. When false, only `box_id` runs.

For `input_form`, non-`propagate` fields in the body are persisted as `input.json` (or `config.output_filename`) and (when propagate is true) flow downstream.

Response `200`:

```json
{
  "run": { "id": "...", "name": "...", "app_id": "...", "execution": { "status": "succeeded" }, "value": ..., "last_good_value": ..., "stale": false },
  "inspect": { "project": { }, "boxes": [ ], "edges": [ ], "publications": [ ], "cursor": "main@N" }
}
```

`404` if the project or box does not exist.

Emits durable history (`box.ran` / `box.failed`) and live SSE frames `box.updated` (per box) plus `run.finished` (final `RunResult`).

A successful run clears `stale: false` on the refreshed box.

On `fetch_data` / `ai_prompt` / `ai_search` network or parse failure: box `execution.status` is `"error"`, `error` carries a clean message, outputs and `last_good_value` are preserved (no server trap/exit).

For `river-levels`, run **Gauge readings** three times:

1. Publication `river.json` Mill Bridge `m = 0.92`
2. Convert fails on `"offline"`; publication stays `0.92`
3. Publication updates to `0.96`

For `northeast`, run **New York leases** once: publication `offers.json` contains active NYC/Albany rows (IDs 1, 2, 3).

### `POST /api/v2/projects/{id}/boxes/{box_id}/duplicate`

Clones `box_id` into a new box in the same project:

- Copies `app_id` / kind, `config`, current `value`, `last_good_value`, `status`, `stale`, and all **incoming (upstream) edges** so the duplicate is wired to the same inputs and immediately shows the same data (never blank).
- Places the clone in empty canvas space: tries `(x, y + 220)` first, then `(x + 40k, y + 40k)` stepping until the origin does not overlap any existing box within 80px. Title is `"<title> copy"`.
- Persists to DB + history and emits SSE `box.created` / `project.updated`.

Response `201`:

```json
{
  "box": { /* cloned BoxNode */ },
  "inspect": { /* full Inspect */ }
}
```

`404` if the project or box does not exist.

### `GET /api/v2/projects/{id}/boxes/{box_id}/history`

Optional `?limit=25` (default 25). Newest-first snapshots of what that individual box held across past edits and runs (so the UI can show per-box History next to Exact Data without scrubbing the whole canvas).

```json
{
  "box_id": "...",
  "entries": [
    { "seq": 3, "timestamp": 0, "status": "succeeded", "value": { }, "error": "" }
  ]
}
```

`404` if the project or box does not exist.

## Edges

### `POST /api/v2/projects/{id}/edges`

```json
{ "src_box_id": "...", "dst_box_id": "...", "alias": "levels", "filename": "readings.json" }
```

### `DELETE /api/v2/projects/{id}/edges/{edge_id}`

`204` on success.

## Built-in tools

| `app_id` | Config highlights | Behavior |
|---|---|---|
| `asset_table` / `data_table` | staged outputs / `rows` | Seed/table source; run marks succeeded; config `rows` recomputed locally on edit |
| `input_form` | `title`, `fields`, optional `values`, `output_filename` | Accepts run JSON payload → `input.json`; config `values` (or field `value`s) recomputed locally on edit |
| `fetch_data` | `url`, `output_filename`, optional `responses`, optional **`extract_path`** | `fixture:readings` cycles fixtures; `http(s)://` GET via `Fetch`; marked `stale` on upstream edits (no auto-fetch) |
| `transform_data` | `expression` **or** `filter` / `fields` / `sort` / `sort_dir` / `limit`; `mode: "fx_allocation"` | River convert; declarative filters; FX holdings × rates → allocation rows; recomputed in-process on upstream edits |
| `publish_files` | `slots[{slot_name,source_filter}]` | Writes publications; recomputed locally on upstream edits |
| `ai_prompt` | `user_prompt_template`, `system_prompt`, `model`, `output_filename` | Renders `{{inputs}}` / `{{alias}}` / `{{alias.file}}` and calls OpenRouter; missing key → `ai_not_configured`; marked `stale` on upstream edits (value preserved) |
| `ai_search` | `query_template`, `system_prompt`, `model` | Calls OpenRouter; missing key → `ai_not_configured`; marked `stale` on upstream edits |
| `timer` | `interval_sec` and/or `label`, optional `calendar` | Manual run emits `tick.json`; marked `stale` on upstream edits |

### `fetch_data` `extract_path`

- `"hits"` — Algolia HN: use the `hits` array.
- `"hourly"` — Open-Meteo columnar `hourly` object → row array with friendly keys (`hour`, `temp_c`, `wind_kmh`, `rain_mm`).
- `"rates"` — Frankfurter `rates` map → `[{ "symbol", "rate" }, ...]`.
- Dot paths are supported for nested objects. Arrays pass through; other JSON is returned as-is after the walk.

## History & events

### `GET /api/v2/projects/{id}/history`

```json
[
  {
    "seq": 1,
    "cursor": "main@1",
    "kind": "project.created",
    "box_id": "",
    "message": "Seeded coast-weather",
    "recorded_at_ms": 0
  }
]
```

History kinds also include `proposal.applied`.

### `GET /api/v2/projects/{id}/events?after={seq}`

SSE (`Content-Type: text/event-stream`). Replays durable events with `seq > after`, then stays open for live frames:

```
event: event
id: 3
data: {"seq":3,"cursor":"main@3","kind":"box.ran","box_id":"...","message":"Ran hourly_feed","recorded_at_ms":0}
```

Live run also publishes:

```
event: box.updated
data: { /* BoxNode */ }

event: run.finished
data: { "run": { /* BoxNode */ }, "inspect": { /* Inspect */ } }
```

Duplicate also publishes:

```
event: box.created
data: { /* BoxNode */ }

event: project.updated
data: { /* Inspect */ }
```

## Assistant threads

### `GET /api/v2/projects/{id}/threads`

### `POST /api/v2/projects/{id}/threads`

```json
{ "title": "Ask" }
```

### `GET /api/v2/projects/{id}/threads/{tid}`

```json
{
  "thread": { "id": "...", "project_id": "...", "title": "Ask", "created_at_ms": 0 },
  "messages": [{ "id": "...", "thread_id": "...", "role": "user", "content": "...", "created_at_ms": 0 }]
}
```

### `POST /api/v2/projects/{id}/threads/{tid}/messages`

Request:

```json
{ "message": "How high is Mill Bridge?", "model": "openrouter/auto" }
```

Response: SSE stream (no egress confirmation):

```
event: turn
data: {"id":"...","role":"assistant"}

event: delta
data: {"text":"..."}

event: done
data: {"id":"...","content":"..."}
```

On failure:

```
event: error
data: {"code":"","message":"..."}
```

When `OPENROUTER_API_KEY` is missing or empty (env and `.env`):

```
event: error
data: {"code":"ai_not_configured","message":"OpenRouter API key not configured. Add OPENROUTER_API_KEY to your .env file and restart AUTO."}
```

The same `ai_not_configured` structured error is recorded on `ai_prompt` / `ai_search` box runs (`execution.status = "error"`, human message in `execution.error`, `{code,message}` in `execution.summary`).

When the model reply contains a line `PROPOSAL:{...}` with `kind` of `add_box`, `update_box`, or `add_edge`, the server persists the proposal and emits:

```
event: proposal
data: {"proposal":{"id":"...","project_id":"...","kind":"add_box","payload":{...},"status":"ready",...}}
```

`done` may also include `"proposal": { ... }` (or `null`).

OpenRouter: `POST https://openrouter.ai/api/v1/chat/completions`. API key from `OPENROUTER_API_KEY` or `.env` (never committed).

## Proposals

### `GET /api/v2/projects/{id}/proposals/{pid}`

Returns the stored proposal object.

### `POST /api/v2/projects/{id}/proposals/{pid}/apply`

Applies a `ready` proposal atomically (`add_box` / `update_box` / `add_edge`), marks it `applied`, and appends a `proposal.applied` history event. Response `200`: the updated proposal. `409` with `proposal_stale` if not ready.

## Health & SPA

- `GET /api/v2/health` → `{ "ok": true, "ai_configured": true|false, "ai_provider": "openrouter" }`
  - `ai_configured` is `true` iff the process environment variable `OPENROUTER_API_KEY` is non-empty
  - `ai_provider` is always `"openrouter"`
- Non-API `GET` routes serve `web/dist` (override with `AUTO_WEB_DIST`) when present:
  - `/` and top-level static files (`favicon.ico`, …)
  - `/assets/*` with accurate `Content-Type` for `.js`, `.css`, `.svg`, `.png`, `.ico`, `.json`, `.woff2`, `.html`
  - `..` path traversal rejected (`400`)
  - Missing static assets under `/assets/` (or known extensions) → `404`
  - Other non-`/api/*` paths fall back to `index.html` for client-side routing
  - If `web/dist/index.html` is absent → plain-text backend placeholder

## Effects (tests)

| Concern | Live | Test |
|---|---|---|
| SQLite | `sql.sqlite.Open` | `sql.sqlite.Memory` |
| Clock | host clock | `std.sys.Clock.Live` / fixed as needed |
| OpenRouter / HTTP GET | `http.ClientFetch` + `http.DnsLookup` + `auto.fetch.Fetch.Live` | `http.Client.Stub` + `auto.fetch.Fetch.Live` |
| SSE hub | `http.SseHub.Memory` | `http.SseHub.MemoryWithKey` |
