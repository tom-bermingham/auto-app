# AUTO

AUTO runs a graph of file-producing automations on one machine. The `auto` executable serves the operator interface, public forms, API, and published files. SQLite and the file store live under `--data-dir` (default `./.auto-data`). Only the build requires Node.

## Build and start

Use a recent stable Rust toolchain, a C compiler, Node 22 and npm. From the repository root:

```sh
make release
./target/release/auto serve
```

Open [127.0.0.1:4200](http://127.0.0.1:4200) in a WebGL2 browser. On first launch, enter an operator password in the terminal. For unattended setup provide `AUTO_ADMIN_USER` (default `admin`) and `AUTO_ADMIN_PASSWORD` on first launch only. Use `auto user add NAME` for additional trusted operators. All operators share access to all projects.

For a disposable single-user demo, use `auto --data-dir ./target/demo serve --no-auth-local`. This grants every local process operator access. Never proxy that mode to the network.

## First flow

The default starter is **Asset Library + Offer Feed**. Add a file to **Offer Assets & Table**, enter its filename in a row’s `hero_asset` column, and commit the assets. Follow the downstream executions to **Public Feed Endpoint**. Its `offers.json` slot contains links to the published files. Rows with no associated asset have `asset_url: null`. Treat published URLs as credentials; anyone with a link can use it until it expires or is revoked.

Each box runs independently. Running **Build Offer Feed JSON** again uses the current upstream files without repeating the upload. On failure, inspect execution history; the published link keeps serving the last successful output.

The research starter requires `XAI_API_KEY` and `OPENAI_API_KEY` in the vault. Provider requests may incur charges. Set secrets interactively with `auto secret set XAI_API_KEY`. Do not place API keys in box configurations, which are visible to operators and included in project exports.

## Operations

Use the same data directory for the server and its CLI. Examples assume `auto` is on `PATH`:

```sh
auto run asset-library-offer-feed 'Offer Assets & Table' --watch
auto tail asset-library-offer-feed --json
auto export asset-library-offer-feed --output offers.auto.toml
auto export asset-library-offer-feed --bundle offers.auto.tar.zst
auto import offers.auto.tar.zst --slug offers-copy
auto backup ./backup-01
auto restore ./backup-01 ./restored
```

Back up `master.key` separately and securely. Before starting a restored instance, supply its original key with `AUTO_MASTER_KEY_FILE` or `AUTO_MASTER_KEY` (64 hex characters). The restored host starts paused. Inspect it before running `auto --data-dir ./restored resume`; resuming may cause external side effects.

For offline rotation, stop AUTO, retain the old key for old backups and prepare a separate, owner-readable file containing a fresh 32-byte random key encoded as hex. Run `auto secret rotate-key --new-key-file /secure/next.key`, then configure `AUTO_MASTER_KEY_FILE=/secure/next.key` for subsequent commands and service restarts. The command does not overwrite the original file.

For deployment, keep the data directory private, set `AUTO_PUBLIC_URL` to the external HTTPS origin, and forward HTTP and WebSocket traffic through a TLS reverse proxy. Restrict `/metrics` to trusted clients and avoid logging capability URLs. Use `/api/health/live` and `/api/health/ready` for probes. Only allowlist trusted internal HTTP destinations with `AUTO_HTTP_ALLOWLIST`.

## Verification

- `make test` installs the locked frontend dependencies, type-checks and builds the UI, and runs the frontend and Rust suites. Integration tests start temporary loopback servers and use local sockets.
- `auto bench --all` runs the native benchmarks. Allow several GB of temporary space for the streaming and publishing workloads. Use `--durability balanced` only when the weaker durability guarantee is acceptable.
- Open `/bench.html` on the running host for the renderer benchmark. Keep the tab visible. It measures browser frame intervals after warmup with 2,000 boxes, 4,000 edges and 200 pulses. Results depend on resolution, GPU and display refresh rate.

See [SPEC.md](SPEC.md) for the design and performance targets. Targets are not guarantees for a particular host.
