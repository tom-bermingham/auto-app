# AUTO Blood `/api/v2` contract (Milestone 2)

Blood package under `blood/`, pinned to toolchain **0.0.25**. No multi-user auth, vault crypto, capability links, or WebSockets. Projects start active. OpenRouter assistant turns stream over SSE without egress confirmation modals.

Base URL: `http://127.0.0.1:$AUTO_PORT` (default `8080`). Database: `AUTO_DB` (default `auto.db`), SQLite WAL via `sql.sqlite`.

Milestone 2 is **additive** on Milestone 1: existing `/api/v2` and SSE shapes below remain unchanged unless marked *extension*.

## Projects

### `GET /api/v2/projects`

```json
[{ "id": "...", "name": "River levels", "slug": "river-levels", "created_at_ms": 0 }]
```

### `POST /api/v2/projects`

Request:

```json
{ "name": "River levels", "example": "river-levels" }
```

`example` may be `""` (blank project), `"river-levels"` (Stations → Gauge readings → Convert → River feed), or `"northeast"` (*extension*: Lease offers → New York leases → Publish offers, plus a weekday timer).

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
      "name": "Gauge readings",
      "app_id": "fetch_data",
      "pos_x": -407.0,
      "pos_y": 130.0,
      "config": { },
      "execution": { "status": "succeeded", "error": "", "summary": null },
      "outputs": { "readings.json": [ ] }
    }
  ],
  "edges": [
    { "id": "...", "src_box_id": "...", "dst_box_id": "...", "alias": "levels", "filename": "readings.json" }
  ],
  "publications": [
    { "slot": "river.json", "content": [{ "name": "Mill Bridge", "m": 0.92 }], "box_id": "...", "updated_at_ms": 0 }
  ],
  "cursor": "main@3"
}
```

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

Runs the box and propagates along outbound DAG edges. Records `box.ran` / `box.failed` history events. Response: the updated box node.

Optional JSON body (*extension*): for `input_form`, the body is persisted as `input.json` (or `config.output_filename`) and propagated downstream. Other apps ignore an empty/`{}` body.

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

## Built-in tools (*extension*)

| `app_id` | Config highlights | Behavior |
|---|---|---|
| `asset_table` | staged outputs | Seed/table source; run marks succeeded |
| `input_form` | `title`, `fields`, `output_filename` | Accepts run JSON payload → `input.json` |
| `fetch_data` | `url`, `output_filename`, optional `responses` | `fixture:readings` cycles fixtures; `http://` / `https://` GET via `Fetch` (`ClientFetch` live, `http.Client.Stub` in tests) |
| `transform_data` | `expression` **or** `filter` / `fields` / `sort` / `limit` | River convert expression; declarative `field == value`, `!=`, numeric compares, `and`/`or`, projection, sort, limit |
| `publish_files` | `slots[{slot_name,source_filter}]` | Writes publications |
| `ai_prompt` | `user_prompt_template`, `system_prompt`, `model`, `output_filename` | Renders `{{inputs}}` / `{{alias}}` and calls OpenRouter |
| `ai_search` | `query_template`, `system_prompt`, `model` | OpenRouter when keyed; otherwise deterministic local substring/field search over upstream rows |
| `timer` | `interval_sec` and/or `label`, optional `calendar` | Manual run emits `tick.json`; outbound edges optionally propagate |

## History & events

### `GET /api/v2/projects/{id}/history`

```json
[
  {
    "seq": 1,
    "cursor": "main@1",
    "kind": "project.created",
    "box_id": "",
    "message": "Seeded river-levels",
    "recorded_at_ms": 0
  }
]
```

History kinds also include `proposal.applied` (*extension*).

### `GET /api/v2/projects/{id}/events?after={seq}`

SSE (`Content-Type: text/event-stream`). Replays durable events with `seq > after`, then stays open for live `event` frames:

```
event: event
id: 3
data: {"seq":3,"cursor":"main@3","kind":"box.ran","box_id":"...","message":"Ran Gauge readings","recorded_at_ms":0}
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
data: {"message":"..."}
```

*Extension:* when the model reply contains a line `PROPOSAL:{...}` with `kind` of `add_box`, `update_box`, or `add_edge`, the server persists the proposal and emits:

```
event: proposal
data: {"proposal":{"id":"...","project_id":"...","kind":"add_box","payload":{...},"status":"ready",...}}
```

`done` may also include `"proposal": { ... }` (or `null`).

OpenRouter: `POST https://openrouter.ai/api/v1/chat/completions`. API key from `OPENROUTER_API_KEY` or `.env` (never committed).

## Proposals (*extension*)

### `GET /api/v2/projects/{id}/proposals/{pid}`

Returns the stored proposal object.

### `POST /api/v2/projects/{id}/proposals/{pid}/apply`

Applies a `ready` proposal atomically (`add_box` / `update_box` / `add_edge`), marks it `applied`, and appends a `proposal.applied` history event. Response `200`: the updated proposal. `409` with `proposal_stale` if not ready.

## Health & SPA

- `GET /api/v2/health` → `{ "ok": true }`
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
