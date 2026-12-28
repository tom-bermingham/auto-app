# AUTO Blood `/api/v2` contract (Milestone 1)

Blood package under `blood/`, pinned to toolchain **0.0.25**. No multi-user auth, vault crypto, capability links, or WebSockets. Projects start active. OpenRouter assistant turns stream over SSE without egress confirmation modals.

Base URL: `http://127.0.0.1:$AUTO_PORT` (default `8080`). Database: `AUTO_DB` (default `auto.db`), SQLite WAL via `sql.sqlite`.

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

`example` may be `""` (blank project) or `"river-levels"` (Stations → Gauge readings → Convert → River feed).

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

For `river-levels`, run **Gauge readings** three times:

1. Publication `river.json` Mill Bridge `m = 0.92`
2. Convert fails on `"offline"`; publication stays `0.92`
3. Publication updates to `0.96`

## Edges

### `POST /api/v2/projects/{id}/edges`

```json
{ "src_box_id": "...", "dst_box_id": "...", "alias": "levels", "filename": "readings.json" }
```

### `DELETE /api/v2/projects/{id}/edges/{edge_id}`

`204` on success.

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

OpenRouter: `POST https://openrouter.ai/api/v1/chat/completions`. API key from `OPENROUTER_API_KEY` or `.env` (never committed).

## Health & SPA

- `GET /api/v2/health` → `{ "ok": true }`
- Non-API routes serve `web/dist` when present (SPA fallback to `index.html`).

## Effects (tests)

| Concern | Live | Test |
|---|---|---|
| SQLite | `sql.sqlite.Open` | `sql.sqlite.Memory` |
| Clock | host clock | `std.sys.Clock.Live` / fixed as needed |
| OpenRouter | `http.ClientFetch` + `http.DnsLookup` | `http.Client.Stub` |
| SSE hub | `http.SseHub.Memory` | `http.SseHub.MemoryWithKey` |
