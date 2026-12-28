# AUTO Blood `/api/v2` contract (Milestone 3)

Blood package under `blood/`, pinned to toolchain **0.0.25**. No multi-user auth, vault crypto, capability links, or WebSockets. Projects start active. OpenRouter assistant turns stream over SSE without egress confirmation modals.

Base URL: `http://127.0.0.1:$AUTO_PORT` (default `8080`). Database: `AUTO_DB` (default `auto.db`), SQLite WAL via `sql.sqlite`.

Milestone 3 is **additive** on Milestone 2: living example catalog, rich initial box values / `last_good_value`, `fetch_data` `extract_path`, and single-box Run returning inspect + SSE `box.updated` / `run.finished`.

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
      "tagline": "Holdings table + live public FX/market quotes → allocation & AI brief",
      "description": "...",
      "box_count": 4
    },
    {
      "id": "culture-radar",
      "name": "Reading & Culture Radar",
      "tagline": "Live Hacker News front-page JSON → filtered shortlist → daily editorial folio",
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
      "last_good_value": [ ]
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

`?at=main@{seq}` returns the inspect snapshot recorded with that history event (time-ruler scrubbing).

## Boxes

### `POST /api/v2/projects/{id}/boxes`

```json
{ "name": "Tool", "app_id": "transform_data", "pos_x": 0, "pos_y": 0, "config": { "expression": "." } }
```

### `PATCH /api/v2/projects/{id}/boxes/{box_id}`

```json
{ "name": "Renamed", "pos_x": 10.0, "pos_y": 20.0, "config": { } }
```

All fields optional.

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
  "run": { "id": "...", "name": "...", "app_id": "...", "execution": { "status": "succeeded" }, "value": ..., "last_good_value": ... },
  "inspect": { "project": { }, "boxes": [ ], "edges": [ ], "publications": [ ], "cursor": "main@N" }
}
```

`404` if the project or box does not exist.

Emits durable history (`box.ran` / `box.failed`) and live SSE frames `box.updated` (per box) plus `run.finished` (final `RunResult`).

On `fetch_data` / `ai_prompt` / `ai_search` network or parse failure: box `execution.status` is `"error"`, `error` carries a clean message, outputs and `last_good_value` are preserved (no server trap/exit).

For `river-levels`, run **Gauge readings** three times:

1. Publication `river.json` Mill Bridge `m = 0.92`
2. Convert fails on `"offline"`; publication stays `0.92`
3. Publication updates to `0.96`

For `northeast`, run **New York leases** once: publication `offers.json` contains active NYC/Albany rows (IDs 1, 2, 3).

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
| `asset_table` / `data_table` | staged outputs | Seed/table source; run marks succeeded |
| `input_form` | `title`, `fields`, `output_filename` | Accepts run JSON payload → `input.json` |
| `fetch_data` | `url`, `output_filename`, optional `responses`, optional **`extract_path`** | `fixture:readings` cycles fixtures; `http(s)://` GET via `Fetch`; `extract_path` (e.g. `"hits"`, `"hourly"`, `"rates"`) normalizes nested JSON / columnar time-series / rate maps into row arrays |
| `transform_data` | `expression` **or** `filter` / `fields` / `sort` / `sort_dir` / `limit`; `mode: "fx_allocation"` | River convert; declarative filters; FX holdings × rates → allocation rows |
| `publish_files` | `slots[{slot_name,source_filter}]` | Writes publications |
| `ai_prompt` | `user_prompt_template`, `system_prompt`, `model`, `output_filename` | Renders `{{inputs}}` / `{{alias}}` / `{{alias.file}}` and calls OpenRouter; missing key → `ai_not_configured` |
| `ai_search` | `query_template`, `system_prompt`, `model` | Calls OpenRouter; missing key → `ai_not_configured` |
| `timer` | `interval_sec` and/or `label`, optional `calendar` | Manual run emits `tick.json`; outbound edges optionally propagate |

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
