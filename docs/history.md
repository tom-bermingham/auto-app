# Version history and editable projects

Each project has one local transaction sequence across all branches. The writer stages touched records with SQLite triggers and writes each accepted operation and its evidence inside the same savepoint. Runtime changes advance the sequence. Changes to the brief, executable settings, files or shared views also create a revision. A revision records its parent and, on a merge, the source parent. No Git server is required.

Start the host in one terminal with `auto serve`. Use the same data directory for all commands. The examples below use the project slug `river-levels`.

## Inspect and branch

```sh
auto project create river-levels --example river-levels
auto history river-levels
auto commit river-levels original -m "Before changing conversion"
auto branch river-levels proposed --at original
auto inspect river-levels --at proposed
auto export river-levels --directory ./working --at proposed
```

A cursor can be a branch name, commit name, project sequence such as `main@1`, or RFC 3339 timestamp. A timestamp selects the last recorded transaction at or before that instant on main. A branch starts with a copy of the selected definition and references to the evidence at its fork. Recorded results are available for comparison. Schedules, workers, pending jobs and publishing grants stay on main.

## Edit the checkout

The checkout is a working copy for its originating host. Keep `.auto-base.json` alongside the files. It stores the project, branch, cursor and expected head. In an ordinary editor, change `BRIEF.md`, edit a transform under `expressions/`, or replace a named input under `assets/`. In `project.auto.toml`, configure tools and connections, edit a view or change example tests. Tests and open items use JSON strings so JSON null survives round trips. Editable object keys in this directory preserve host identities. To add an asset, add its entry under `assets` in TOML, set `media_type` and save the file under the matching directory. Applying computes digests and lengths.

```sh
auto apply river-levels --directory ./working --dry-run
auto apply river-levels --directory ./working
auto diff river-levels original proposed
auto merge river-levels proposed --dry-run
auto merge river-levels proposed
```

The preview checks the captured branch head, validates the complete candidate and lists changes. Applying rechecks the head in the writer transaction. A stale base leaves the local files intact. Obtain a fresh checkout in a different directory to compare another author's edits. The CLI stages changed asset bytes before committing one definition revision. A failed commit may leave unreferenced staged bytes.

A merge requires both branch heads. To bind approval to the exact previewed pair, supply `--expected-head` and `--source-head` using the values in the dry run. Otherwise the CLI reads both heads immediately before applying. For a conflict, use `--resolutions '{"/brief":"theirs"}'` with the exact paths from the preview. The accepted choices are `ours` and `theirs`. Use `--base` with a common ancestor revision ID if there are several merge bases. Include `--branch NAME` to target a branch other than main.

```sh
auto revert river-levels original --dry-run
auto revert river-levels original
```

Use repeated `--id` arguments for a selection of objects. Reverting records a new revision. A merge, revert or checkout apply starts no boxes and changes no published bytes. Changes to connections, protected destinations, external calls, reviewer configuration or schedules pause main for explicit reactivation. Check the project state before enabling production.

## Portable copies

```sh
auto export river-levels --at original -o river.auto.toml
auto export river-levels --at original --bundle river.auto.tar.zst
auto import river.auto.tar.zst --slug copy
```

A standalone TOML export holds portable keys, app versions, configuration, the brief, examples, views and asset references. Use the compressed archive to include file bytes. On import, the host checks the archive paths, declared sizes, hashes and graph references and allocates fresh host IDs. Imports start paused. The archive excludes operational history, grants, private messages and credential storage. A host backup is the copy that includes history.

## HTTP operations

Prefix the following paths with `/api/v2/projects/{project}`. All operations require a project grant. Supply a distinct `Idempotency-Key` for each mutation and reuse it for a retry of the same request.

| Request | Input |
| --- | --- |
| GET /graph or /snapshot | Optional `at` cursor. Returns the resolved cursor, authored objects, runtime pointers, published slots and up to 256 recent executions. |
| GET /checkout | Optional `at`. Returns the complete authored document and expected base head. |
| GET /history | Optional exclusive `before` sequence and `limit` of 1 to 1000. Returned events are newest first. |
| GET /diff | `from` and `to` cursors. Changes to recorded outputs are listed separately. |
| GET /evidence/{kind}/{id} | Optional `at`. Read an individual object such as an execution or attempt at a cursor. |
| POST /branches or /commits | JSON with `name`, optional `at` and commit `message`. |
| POST /edits | `branch`, `expected_head` and either a complete `document` or a recursive object `patch`. Null in a patch removes a key. Arrays replace whole arrays. |
| POST /merges | `branch`, `expected_head`, `source`, `source_head`, optional `resolutions` and `base`. |
| POST /reverts | `branch`, `expected_head`, `at`, optional `ids` array. |
| POST /exports | Query parameters `at` and `bundle=true` for a compressed archive. Defaults to TOML. |

Edits, merges and reverts support `dry_run: true`. Host administrators can POST raw bytes to `/api/v2/imports` with media type `application/toml` or `application/zstd` and optional `slug` query parameter.
