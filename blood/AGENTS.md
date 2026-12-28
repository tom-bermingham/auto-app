# AUTO agent guide (Blood engine)

Authoritative notes for AI agents writing AUTO project specs and running `auto validate` / `auto check`.

Expressions use **AUTO’s built-in grammar — not jq**. Unknown expression syntax fails with `invalid_expression` (never silently pass rows through).

## CLI

```text
auto serve
auto validate <file.json>   # structural only; exit 1 on issues
auto check <file.json>      # validate + offline fixture run; exit 1 on box errors
auto help | auto --help | auto -h
```

`auto check` prints `{ "ok", "warnings", "inspect" }`. Box execution `error`/`failed` → `ok: false` and non-zero exit. Display shape mismatches are **warnings** only.

### Env

| Var | Purpose |
|---|---|
| `AUTO_PORT` | Listen port (default `8080`) |
| `AUTO_DB` | SQLite path (default `auto.db`) |
| `AUTO_WEB_DIST` | SPA root (default `web/dist`) |
| `OPENROUTER_API_KEY` | Live `ai_prompt` / `ai_search` |
| `AUTO_TODAY` | Pin `today()` to `YYYY-MM-DD` (also `spec.today`) |

## Spec shape

```json
{
  "version": 1,
  "name": "…",
  "today": "2026-12-31",
  "boxes": [
    {
      "id": "bills",
      "app_id": "data_table",
      "title": "bills",
      "display": "list_total",
      "config": { },
      "fixture": [ ]
    }
  ],
  "edges": [{ "from": "id_or_title", "to": "id_or_title" }]
}
```

- Box ids are **project-scoped** (two projects may both use `thresholds`).
- Duplicate ids in one project → `duplicate_box_id` (validate / `409` on apply).
- `$ref.field` resolves against edge **alias**, source box **id**, and source box **title** (case-insensitive / slug-normalized). Unresolved → `unresolved_ref` with available upstream + closest-name hint. Unknown field on a resolved box suggests the closest **field** (e.g. `did you mean 'window.days_ahead'?`), not the box name.
- Unknown unquoted identifiers in comparisons / derive (typos like `itme`, `tru`, `targt`) → `unresolved_ref` (never silent string literals, never `type_mismatch` pretending the typo is a string).
- Unsupported operators `===` / `!==` → `invalid_expression`.
- Type-mismatched ordered compares (ISO date vs number, non-numeric string vs number) → `type_mismatch`.
- Downstream of a failed upstream box → `upstream_failed` (not `"transform expects an array input"`).
- `cycle_detected` includes the cycle path (`a -> b -> a`).
- `unknown_app_id` lists allowed app ids.
- Edge `from`/`to` typos include a `did you mean '<closest>'?` hint against box ids/titles.
- `PUT …/spec` response includes top-level `errors` (mirrors `inspect.errors`) and `ok`.

## `transform_data` pipeline

Order: **join → derive → filter → project/fields → sort → limit → aggregate**.

### `filter`

Boolean predicates: `&&` / `||` / `and` / `or`, comparisons (`== != < <= > >=`), row fields, `$box.field`, `today()`, `days_until(field)`.

### `join`

```json
"join": { "on": "item", "left": "price_list", "right": "watchlist", "how": "inner" }
```

`left`/`right` default to the first two upstream array boxes; `how` defaults to `inner`.

### `derive`

```json
"derive": { "days_left": "days_until(due)", "ok": "rain_mm <= $limits.max_rain" }
```

Supports `+ - * /`, `days_until(...)`, and boolean predicates.

### `aggregate` / expression shorthands

```json
"aggregate": { "op": "sum", "field": "amount", "as": "total", "group_by": "optional" }
```

Shorthands: `sum(amount)`, `count()`, `min(field)`, `max(field)`, `avg(field)`.

Single-value aggregates return an object like `{ "total": 94.5, "count": 1 }`.

### Date math

- `today()` → `YYYY-MM-DD` (`AUTO_TODAY` or `spec.today` override).
- `today() + N` / `today() - N` / `today() + $window.days_ahead` → ISO date.
- `days_until(due)` → signed integer days from `today()` to an ISO field.

## `fetch_data` fixtures + `extract_path`

If `config.extract_path` is set (e.g. `"hourly"`) and `fixture` is a **raw JSON object**, `auto check` / spec apply runs the same extractor as live fetch (columnar Open-Meteo → row array). If the fixture is already an array of rows, it is kept as-is.

## `display` hint

Canonical values:

`auto` | `metric` | `list_total` | `hour_status` | `target_gauge` | `allocation` | `sparkline` | `table` | `prose`

Set top-level `"display"` or `"config.display"`. Unknown values → `invalid_config` with the allowed list.

### Studio inference (when `auto` / omitted)

| Shape | Inferred |
|---|---|
| Single numeric aggregate / scalar | `metric` |
| Rows with an amount/value column | `list_total` |
| 1–6 targeted hours or `ok`/`pass` boolean | `hour_status` |
| Rows with label + current + target | `target_gauge` |
| Rows with `share_pct` | `allocation` |
| Rows with hour/time + numeric | `sparkline` |
| String / markdown | `prose` |

Set `"display"` explicitly when column names differ from these heuristics.

### `auto check` shape warnings

Explicit display other than `auto`/`table` is checked against evaluated output; mismatches emit `display_shape_mismatch` warnings (non-fatal):

| display | expects |
|---|---|
| `metric` | scalar or 1-row/object aggregate with a numeric field |
| `list_total` | array of objects with ≥1 numeric amount/value column |
| `hour_status` | array of objects with `hour` or `ok`/`pass` |
| `target_gauge` | array of objects with ≥2 numeric columns |
| `allocation` | array of objects with `share_pct` |
| `sparkline` | array of objects with hour/time + numeric |
| `prose` | string / markdown |

## Schema

`GET /api/v2/schema` mirrors this guide (transform grammar, refs, fixtures, display enum, example briefs, CLI/env).

## Acceptance fixtures

Under `blood/testdata/specs/`:

- `bills-due-soon.json` — `days_until` window + `sum(amount)` → Electric / total `94.5`
- `bike-commute-check.json` — raw Open-Meteo fixture + `extract_path: hourly` → commute hours
- `price-watch.json` — key join + `price <= target_price` → 2 deals
