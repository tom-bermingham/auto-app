# Operating the box engine

## Choose how each input arrives

A data connection has an alias on its receiving box. Save its behaviour under that box’s `config.inputs` map. The same settings travel with the box configuration in project exports. Keep aliases stable when editing a connection. The following JSON is a transform configuration.

```json
{
  "mode": "collection",
  "expression": ".invoice[\"invoice.json\"].total == .order[\"order.json\"].total",
  "inputs": {
    "invoice": { "trigger": "trigger", "resolution": "matching", "min_files": 1 },
    "order": { "trigger": "reference", "resolution": "matching", "min_files": 1 },
    "rates": { "trigger": "reference", "resolution": "latest", "required": false }
  },
  "matching": {
    "key": "invoice_id",
    "ttl_ms": 86400000,
    "max_open": 1024,
    "duplicates": "first_wins",
    "late": "reject",
    "timeout": "expire",
    "mode": "one_to_one"
  }
}
```

An invoice starts a reconciliation. An order may precede the invoice or complete an outstanding wait. Both carry the same invoice ID. Rates are captured at invoice arrival if available. Updating rates alone creates no reconciliation.

| Property | Values and behaviour |
| --- | --- |
| `trigger` | `trigger` starts work by default. `reference` contributes data. |
| `resolution` | `latest` captures the current output by default. `matching` joins equal keys within the same receiving definition and wiring. |
| `required` | Defaults to true. A missing optional Latest input becomes empty at admission. A missing required Latest input waits for the first subsequent eligible generation. Manual runs report missing inputs immediately. |
| `min_files` | Minimum number of files after the edge filters run. The tool’s own minimum also applies. |
| `matching.key` | `trace_id` by default, `ancestor:<box-id>` for the producing generation of an ancestor, or a field name such as `invoice_id`. A dotted path such as `order.number` works on JSON objects. |
| `matching.ttl_ms` | One hour for trace and ancestor IDs, 24 hours for business keys. Starts with the first contribution. |
| `matching.max_open` | 1,024 by default. Excess keys are recorded as `match_queue_full` in a `delivery.resolved` event. |
| `matching.duplicates` | `first_wins`, `latest_replaces`, or `error` while the bucket is open. |
| `matching.late` | `reject` records `late_arrival`. `new_bucket` starts another set for that key. |
| `matching.timeout` | `expire` records `match_timeout`. `unmatched` leaves an explicit unmatched diagnostic. |
| `matching.mode` | `one_to_one` by default. `collect_until_trigger` collects reference generations in arrival order up to 1,024 per alias. Keyed collections require distinct filenames within each alias. |

For business keys, set the edge filename filter to select the relevant JSON or CSV. All selected records must agree on a single nonempty string or number. A string containing leading zeroes stays distinct from a number. Parsing is limited to 4 MiB per contribution. Split mixed batches with an upstream transform. An absent, inconsistent or oversized key produces a `correlation_key_missing` delivery receipt. The current key extractor supports field selection. Use a transform to calculate more elaborate keys.

## Save a Transform and run it once

Before previewing a draft, GET `/api/v2/projects/{project}/boxes/{box}/save-and-run`. Keep the returned `expected_head`, `expected_config_rev` and `expected_inputs` with the preview. Each active input alias maps to its generation ID or `null`. When ready, POST those fields plus the full edited `config` to the same address with a fresh `Idempotency-Key`. Keep the `inputs` and `matching` settings unchanged. Change wiring or matching policies separately and preview again.

AUTO saves the revision and accepts one execution in the same transaction on main. A changed head, revision or input returns 409. Admission failure leaves the previous revision intact. A 202 receipt identifies the accepted execution. Its subsequent outcome is recorded separately and success can trigger downstream work. Retry a lost response with the original request and key.

## Interrupted work

Before a mutating HTTP request, a provider request or a Fetch GET with `billable: true`, the engine checks the attempt fence and current box authority. It records a durable intent with an operation key. Cache hits skip this step. Lost replies, cancellation after dispatch and process interruption leave an `outcome_uncertain` record. Check the provider’s records before sending another request. To record the outcome, POST `{"evidence":"Provider receipt 2A"}` to `/api/v2/projects/{project}/effects/{effect}/reconcile` with a fresh `Idempotency-Key`. Reconciliation records evidence and leaves the original execution history intact.

## Host maintenance

Use administrator credentials. All HTTP routes below use the `/api/v2` prefix. Mutations take an `Idempotency-Key`.

* GET `/prunes` previews up to 64 expired generations, affected retries, retained branch and commit names and reclaimable unique output bytes. The project retention period determines eligibility. Removal requires an explicit action. Compare the listed generations, then POST `{"plan":"<digest from GET>"}` to `/prunes`. A changed plan returns a conflict. The corresponding CLI is `auto prune --plan` followed by `auto prune --apply <digest>`.
* POST `/backups` creates a backup in the host’s backups directory. GET `/backups` lists completed backup directories. For a chosen path use `auto backup DEST`. Protect the vault key separately and retain the backup outside the host volume.
* Restore into an empty directory with `auto restore BACKUP DEST`. Sessions are revoked and the restored host starts paused. GET `/resume` lists outstanding work, timers, unresolved effects and grants. POST the reviewed plan digest to `/resume` to resume. Per-project pauses remain in force.

Generation files, draft inputs and multipart attachments are retained as evidence. A completed prune leaves generation metadata and a tombstone. Opening removed bytes returns HTTP 410. Reintroducing identical bytes under another occurrence leaves the earlier tombstone intact.


## Activation

Fetch `GET /api/v2/projects/{project}/activations` for the current pause state, project version and effects. The desktop review window freezes that response when it opens. POST an object containing `version`, `paused: false` and an `effects` map keyed by box ID. Each value is `{"revision":2,"enabled":true}`, with the revision from the review and the boolean selected by the operator. Submit one choice for each listed box. The server checks the complete selection in a single transaction. A stale version, missing box or changed revision causes a conflict. A false choice disables the tool. It leaves existing publications in place. For a timer, the schedule must also be enabled in the timer settings.

A POST to `/state` with `version` and `paused` alone preserves the existing enabled choices. This is the path used by `auto project pause` and `auto project enable`. Check `auto project state PROJECT` before enabling. AI egress, public access links and review decisions have additional controls.
