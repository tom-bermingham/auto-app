# AUTO Blood `/api/v2` contract (Milestone 6)

Blood package under `blood/`, pinned to toolchain **0.0.25**. No multi-user auth, vault crypto, capability links, or WebSockets. Projects start active. OpenRouter assistant turns stream over SSE without egress confirmation modals.

Milestone 6 is **agent-ready deterministic**: loud transform failures (`unresolved_ref`, `invalid_expression`, `type_mismatch`), join/derive/aggregate/date math, project-scoped box ids, `auto help`, expanded `GET /api/v2/schema`, `blood/AGENTS.md`, canonical `config.display` enum + shape warnings, and CI acceptance specs under `blood/testdata/specs/`.

Base URL: `http://127.0.0.1:$AUTO_PORT` (default `8080`). Database: `AUTO_DB` (default `auto.db`), SQLite WAL via `sql.sqlite`.

Milestone 5 is **additive** on Milestone 4: strict field-specific API validation, atomic one-file `GET/PUT …/spec`, offline `auto validate` / `auto check` CLI, upstream form references in `transform_data` filters, and agent schema. Design principle: *Make AUTO so strict, deterministic, and single-file-friendly that an AI agent chooses AUTO over writing a script + HTML frontend.* A box must **never** go blank when an upstream box changes.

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

Unknown `example` is rejected **before** any SQLite insert: `404` `{ "code": "unknown_example", "message": "...", "box": null, "field": "example", "error": "..." }` and `GET /api/v2/projects` count is unchanged (no ghost rows).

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

Inspect (and run results that embed inspect) also include additive summaries:

```json
{
  "errors": [{ "box_id": "...", "error": "..." }],
  "stale": ["..."]
}
```

`?at=main@{seq}` returns the inspect snapshot recorded with that history event (time-ruler scrubbing).

## Schema

### `GET /api/v2/schema`

Self-describing catalog for agents: `allowed_app_ids`, per-app `config_fields` / kind, unified error shape, and the `/spec` JSON format.

Every `400` / `404` / `409` JSON error from `/api/v2/*` uses:

```json
{ "code": "...", "message": "...", "box": null, "field": null, "error": "..." }
```

`box` and `field` are strings when applicable, otherwise `null`. `error` mirrors `message` for older clients. Nested `/spec` validation issues use the same `{ code, message, box, field }` fields (no `box_id`).

## Project spec (one file)

### `GET /api/v2/projects/{id}/spec`

Returns the clean declarative project spec:

```json
{
  "version": 1,
  "name": "...",
  "boxes": [
    { "id": "...", "app_id": "input_form", "title": "...", "config": { }, "x": 0.0, "y": 0.0, "fixture": { } }
  ],
  "edges": [{ "from": "...", "to": "..." }]
}
```

`fixture` is the box's current primary value (or `last_good_value`) so a round-trip preserves starting data.

### `PUT /api/v2/projects/{id}/spec`

Validates the **entire** spec in memory **before** writing anything to SQLite. On any error the existing project is left untouched.

- Missing `boxes[i].id` / `boxes[i].app_id` → `400` unified `{ "code": "missing_field", "field": "boxes[i].id"|"boxes[i].app_id", "message": "...", "box": null, "error": "..." }` (never `invalid_json` / `"expected JSON body"`).
- Other validation failures → `400` with

```json
{ "code": "invalid_spec", "errors": [{ "code": "unknown_app_id", "box": "...", "field": "app_id", "message": "..." }] }
```

Validation covers: missing box `id`/`app_id`, duplicate box IDs, unknown `app_id`, non-object `config`, edges referencing missing box id/title/name, self-loops, duplicate edges, and DAG cycles. Edges may use box `id` **or** `title`/`name` in `from` / `to`.

When valid: boxes omitting `x` or `y` get topological DAG column coordinates automatically (`x = 80 + column * 320`, `y = 120 + row_in_col * 220`). The server replaces boxes & edges, seeds any supplied `fixture` as `value`/`last_good_value`, runs local boxes (`input_form`, `data_table`, `asset_table`, `transform_data`, `publish_files`) in topological order, persists history, and returns `200`:

```json
{ "spec": { }, "inspect": { }, "errors": [], "ok": true }
```

Top-level `errors` mirrors `inspect.errors`; `ok` is `errors.len() == 0` so callers see box execution failures without digging into `inspect`. Duplicate box ids in the request body return `409` `{ "code": "duplicate_box_id", ... }` (not `400 invalid_spec`).

## Boxes

### `POST /api/v2/projects/{id}/boxes`

```json
{ "name": "Tool", "app_id": "transform_data", "pos_x": 0, "pos_y": 0, "config": { "expression": "." } }
```

Strict validation:

| Condition | Status | Body |
|---|---|---|
| Missing `name` / `app_id` | `400` | `{ "code": "missing_field", "message", "box": null, "field": "name"|"app_id", "error" }` |
| Unknown `app_id` | `400` | `{ "code": "unknown_app_id", "message", "box": null, "field": "app_id", "error", "allowed": […​] }` |
| Non-object `config` (string/array/number/bool) | `400` | `{ "code": "invalid_config", "message", "box": null, "field": "config", "error" }` |

### `PATCH /api/v2/projects/{id}/boxes/{box_id}`

```json
{ "name": "Renamed", "pos_x": 10.0, "pos_y": 20.0, "config": { }, "auto_propagate": true }
```

All fields optional. Supplying `app_id` that differs from the existing box → `400` `{ "error", "code": "immutable_field", "field": "app_id" }` (never silent `200`). Non-object `config` → `400` `invalid_config`.

Response `200`:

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
- Places the clone with **card clearance** for ~248px-wide cards: origins with `dx < 270 && dy < 180` count as overlapping. Tries `(x, y + 220)` first, then further `+220` vertically, then `+280` horizontally. Title is `"<title> copy"`.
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

Optional `?limit=25` (default 25). Newest-first snapshots of what that individual box held across past edits and runs. **Only entries where this box's own `value`, `status`, or `error` actually changed** are returned — no-op inspect frames from unrelated drags or duplicates of other boxes are skipped.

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

`alias` may be omitted or empty: it defaults from the source box's name (else id), matching `/spec` ergonomics.

Strict validation (never misleading `"expected JSON body"` for missing fields or boxes):

| Condition | Status | Body |
|---|---|---|
| Missing `src_box_id` | `400` | `{ "code": "missing_field", "field": "source_id", … }` |
| Missing `dst_box_id` | `400` | `{ "code": "missing_field", "field": "target_id", … }` |
| Missing source box | `404` | `{ "code": "box_not_found", "field": "from_box_id", … }` |
| Missing target box | `404` | `{ "code": "box_not_found", "field": "to_box_id", … }` |
| Self-loop (`src == dst`) | `400` | `{ "code": "self_loop", … }` |
| Duplicate edge | `409` | `{ "code": "duplicate_edge", … }` |
| Would create a DAG cycle | `400` | `{ "code": "cycle_detected", … }` |

### `DELETE /api/v2/projects/{id}/edges/{edge_id}`

`204` on success.

## Built-in tools

| `app_id` | Config highlights | Behavior |
|---|---|---|
| `asset_table` / `data_table` | `rows` / `data`, `output_filename` | Seed/table source; **Run** and **PATCH** both read `config.rows` (never ignore edits / never overwrite with `{}`) |
| `input_form` | `title`, `fields`, optional `values`, `output_filename` | Accepts run JSON payload → `input.json`; empty/missing body preserves `config.values` / existing snapshot (does not wipe to `{}`); config `values` recomputed locally on edit |
| `fetch_data` | `url`, `output_filename`, optional `responses`, optional **`extract_path`** | `fixture:readings` cycles fixtures; `http(s)://` GET via `Fetch`; marked `stale` on upstream edits (no auto-fetch); `fixture` in `/spec` seeds offline |
| `transform_data` | `expression` **or** `filter` / `fields` / `sort` / `sort_dir` / `limit`; `mode: "fx_allocation"` | River convert; declarative filters; FX holdings × rates → allocation rows; recomputed in-process on upstream edits. Filter RHS may reference upstream boxes: `$thresholds.min_temp_c` or `thresholds.min_temp_c` (match by edge alias / box id / title) and resolve the live value from that upstream box's current `value`. `coast-weather` `comfort_windows` uses these refs (plus daytime `07:00`–`20:00`) instead of hard-coded thresholds. |
| `publish_files` | `slots[{slot_name,source_filter}]` | Writes publications; recomputed locally on upstream edits |
| `ai_prompt` | `user_prompt_template`, `system_prompt`, `model`, `output_filename` | Renders `{{inputs}}` / `{{alias}}` / `{{alias.file}}` and calls OpenRouter; missing key → `ai_not_configured`; marked `stale` on upstream edits (value preserved); `/spec` `fixture` seeds offline without network |
| `ai_search` | `query_template`, `system_prompt`, `model` | Calls OpenRouter; missing key → `ai_not_configured`; marked `stale` on upstream edits; `/spec` `fixture` seeds offline |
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

## CLI (`auto` binary)

Default (no subcommand) or `auto serve`: unchanged HTTP server on `AUTO_PORT` / `AUTO_DB`.

### `auto validate <file.json>`

Reads a spec JSON file, runs the same atomic validator offline (zero server, zero network).

- Valid → prints `{"ok":true,"boxes":N,"edges":M}` and exits `0`
- Invalid → prints `{"ok":false,"errors":[…​]}` (same issue shape as `invalid_spec`) and exits `1`

### `auto check <file.json>`

Validates the spec, then runs the entire DAG **offline in-memory** (`sql.sqlite.Memory` — never touches live `AUTO_DB`). Uses each box's `config` + optional `fixture`. External boxes (`ai_prompt`, `ai_search`, `fetch_data`, `timer`) without a fixture report `execution.status = "skipped_offline"`. Fixtures on AI/fetch boxes are replayed like seeded values (no OpenRouter / network). Prints the full `inspect`-shaped JSON to stdout. Exit `0` when the DAG is valid with no local errors; otherwise `1`.

## Effects (tests)

| Concern | Live | Test |
|---|---|---|
| SQLite | `sql.sqlite.Open` | `sql.sqlite.Memory` |
| Clock | host clock | `std.sys.Clock.Live` / fixed as needed |
| OpenRouter / HTTP GET | `http.ClientFetch` + `http.DnsLookup` + `auto.fetch.Fetch.Live` | `http.Client.Stub` + `auto.fetch.Fetch.Live` |
| SSE hub | `http.SseHub.Memory` | `http.SseHub.MemoryWithKey` |
| `auto check` | n/a | Always `sql.sqlite.Memory` (no live DB) |
