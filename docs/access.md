# Access, collaboration and local tests

## Sign in on this machine

Run `auto` in the OS account that owns the data directory. The desktop launcher opens the loopback editor. On first use the host creates a local owner. The fragment in the launch URL holds a single-use sign-in ticket, valid for two minutes in the issuing process. Keep the terminal and its output private. Run `auto` again to get another launch URL.

The editor removes the fragment and posts `{"bootstrap":"…"}` to `/api/v2/sessions`. Password sign-in uses the same endpoint with `username` and `password`. Both issue an HttpOnly, SameSite=Strict session cookie and return a CSRF token. Send that value as `X-CSRF-Token` on authenticated cookie writes. Get the current session from `GET /api/v2/sessions/current`. Sign out with `DELETE /api/v2/sessions/current`.

`auto serve --headless` keeps the operator API, event streams, public file downloads and public form API available. Editor resources and HTML form pages return 404.

`auto api` contacts the live loopback host for the selected data directory. The server issues a fresh local control credential in `control/session.json` each time it starts. Treat that file as administrator access. The containing directory and file use Unix modes 0700 and 0600. On Windows the data directory must be private to the owner via its inherited ACL. Do not share or sync it. Public sign-in tickets and local control credentials serve separate functions.

## Give a colleague access

Create the account through the running host. Use stdin for credentials. For instance, the following terminal command accepts a JSON object on stdin.

```sh
auto api POST users -
```

Send a single JSON object with fields `username`, `password` (10–4096 bytes), and `role` (`viewer`, `operator` or `admin`). Use a private terminal and a unique password. Save the returned ID. Existing accounts can be inspected with `auto api GET users`. For a new installation launched directly on a remote listener, provision the first admin with `AUTO_ADMIN_PASSWORD` and optionally `AUTO_ADMIN_USER`. On a host first started locally, create a password-backed admin before enabling remote access. Terminate HTTPS in a trusted reverse proxy, set the matching HTTPS public URL, and keep the plaintext listener private.

```sh
auto project list
auto api PUT projects/PROJECT_ID/grants '{"user_id":"USER_ID","role":"viewer"}'
auto api GET projects/PROJECT_ID/grants
auto api PUT projects/PROJECT_ID/grants '{"user_id":"USER_ID","role":null}'
```

Admins can access all projects. Other users must have a project grant. Both the account role and the grant must allow a write. A viewer can inspect a granted project and ask questions. To disable an account, send `DELETE /api/v2/users/USER_ID`. An administrator can enable the account with `POST /api/v2/users/USER_ID/enable`. Reset credentials with `PUT /api/v2/users/USER_ID/password` and a `password` field. Change account role with `PUT /api/v2/users/USER_ID/role` and a `role` field. Both revoke existing sessions and API tokens. Public links are separate capabilities. Revoke those separately when the audience changes.

An admin can issue a scoped client credential.

```sh
auto api POST tokens '{"name":"reporting","projects":["PROJECT_ID"],"scopes":["projects:read"],"expires_in_days":14}'
auto api GET tokens
auto api DELETE tokens/TOKEN_ID
```

Send the returned secret only in the `Authorization: Bearer …` header over a trusted connection. Use IDs in the token's project list. Omission allows the issuing user's project set. Scope strings include `projects:read`, `projects:write`, `runs:trigger`, and `runs:cancel`. Reserve `ops:admin` and `*` for host administration.

## Reconnect and retry

For a project, request `GET /api/v2/projects/PROJECT_ID/events?after_seq=42` for a page of committed changes. Use `Accept: text/event-stream` to subscribe. Resume with the SSE last event ID, or use `/ws/v2/projects/PROJECT_ID?after=42` for JSON events and ephemeral presence. A client sends a presence message such as `{"type":"presence","x":125,"y":24,"selection":"gauge"}`. Never infer execution state from a cursor moving on another screen.

Supply a unique `Idempotency-Key` for each v2 mutation and keep it when retrying the same request. The CLI supplies one automatically. Set `AUTO_REQUEST_ID` for one command when a stable retry key is needed. For ordinary commands a retry must use the same method, URL, content type and exact body bytes. A changed request using the same key returns 409. History edits store receipts inside their own revision transaction. Other protected commands reserve a key before dispatch. A crash between dispatch and storing the reply leaves a pending receipt. Inspect the affected state before deciding whether another operation is necessary. Session creation, launch ticket issuance, and read-only projections bypass command replay. Replayed credential and thread responses omit sensitive content. Clients which omit the header retain compatibility but lack this guard.

## Rehearse a transform

A preview, box test or suite evaluates local jaq against supplied JSON or a selected execution's captured files. Each request resolves one project cursor. A branch can refer to inputs captured before its fork. These requests cannot run upstream boxes or publish output.

```sh
auto api POST projects/PROJECT_ID/boxes/BOX_ID/preview '{"branch":"main","sample_input":{"price":6},"expression":".price * 2"}'
auto api POST projects/PROJECT_ID/boxes/BOX_ID/tests '{"branch":"draft","execution_id":"EXECUTION_ID","expected":12}'
auto api POST projects/PROJECT_ID/tests '{"tests":[{"name":"Double","box_id":"BOX_ID","input":{"price":6},"assertions":[{"path":"","equals":12}]}]}'
auto api POST projects/PROJECT_ID/tests '{}'
auto api GET projects/PROJECT_ID/tests
```

Tests evaluate the stored branch expression. Only previews accept a temporary expression. An empty suite request reads the project's authored tests. Test receipts record the actor, build, input and config digests, branch, cursor, and result. The latest 100 receipts for a branch include a stale indicator when a box's configuration changed. Assertions use JSON pointers. A missing field differs from a field containing JSON null.

This isolated evaluator supports single-file and collection transforms, JSON fixtures, and captured CSV with the CSV input setting. Batches contain at most 32 cases. Inputs and outputs are each limited to 4 MiB per case, with an 8 MiB total response budget. There are two concurrent preview workers. Streaming JSONL, external calls and action boxes are outside this evaluator.

To stage files, POST multipart form data to `/api/v2/projects/PROJECT_ID/uploads?box_id=BOX_ID` using an existing Files & table box. Staging does not trigger execution.
