# AUTO — Bare-Metal Local-Push Automation Engine

**Complete Product, Architecture, Shader, Execution, and Operations Specification (v2.0)**  
Date: 16 December 2026  
Status: Complete implementation specification  
Target Artifact: Single static native binary (`auto`) with embedded WebGL2 spatial UI and CLI

---

## 1. Product Direction & Design Philosophy

**AUTO** is a self-hosted, single-machine automation engine and spatial control surface built to feel like **precision infrastructure**, not a SaaS workflow builder.

Users open a project on a 120fps custom WebGL2 canvas, wire boxes together, run any box independently, watch live data and AI streams propagate through the graph in real time, inspect real immutable files on disk, and expose any entry form or output file via capability URLs.

There is **no global workflow runner**, **no project-level run object**, and **no requirement to start at the root of a graph**. Every box is an autonomous local actor: it pins its current upstream file generations, executes, atomically commits a new immutable generation to NVMe, and durably pushes notifications to its immediate downstream successors.

### Core Commitments

1. **Single static native binary (`auto`):** Written in Rust. Embeds the HTTP/WebSocket server, durable execution engine, file store, encrypted secret vault, native SIMD JSON transform engine, CLI, and compiled WebGL2 frontend into one ~20 MB executable. Zero external databases, message brokers, or Node.js runtimes.
2. **Sleek infra, not SaaS:** Monochrome obsidian spatial interface with live microsecond telemetry, keyboard-first `Cmd+K` navigation, full CLI parity (`auto run`, `auto tail`, `auto export`), and human-readable declarative TOML graph export/import. No SaaS home-feed clutter, invitation flows, or RBAC bloat in v1.
3. **Custom WebGL2 spatial engine from scratch:** Pure TypeScript + GLSL 300 es instanced SDF nodes, GPU-tessellated Bezier edges with animated light pulses, procedural infinite logarithmic grid, dynamic high-DPI text atlas, selective Kawase bloom, and binary WebSocket telemetry writing directly into GPU buffers with zero React re-renders during execution storms.
4. **Unreal bare-metal performance:** Dedicated single-writer group-commit SQLite WAL thread, sub-millisecond box-to-box dispatch, platform-native zero-copy file cloning (`clonefile` / `FICLONE` / `copy_file_range`), single-pass hardware-accelerated SHA-256, and in-process native SIMD `jaq` transforms.
5. **Local-push immutable generations (file-type agnostic):** Payloads are ordinary local files of any media type (images, JSON, CSV, PDF, video, audio, archives, binary blobs). Every live file record maps to exactly one immutable regular file on disk, owned by one box generation. Running any box clears its current output view at start, consumes a pinned upstream snapshot, and commits a new generation atomically.
6. **AI-native execution without compromising determinism:** First-class `AI Search` and `AI Prompt` apps stream live search steps and tokens ephemerally to the UI during execution while still committing atomic, multi-file structured generations (`result.json`, `synthesis.md`, `sources.json`) — plus token/cost accounting and optional input-hash TTL caching so downstream iteration never re-pays for upstream AI work.
7. **First-class human input & curated file libraries:** `Input Form` works both as an entry-point trigger (in-canvas quick HUD or standalone `/f/:token` capability URL) and as a mid-flow human-in-the-loop pause/review gate (`waiting_human`). `Files & Table` (`asset_table`) lets operators upload and maintain any arbitrary files alongside a structured lookup table, while composable `Publish Files` exposes live public URLs back into downstream transforms via a `manifest.json` output port.
8. **Real-time multiplayer over WebSockets — styled as shared infra:** Multiple operators can work on the same flow simultaneously, seeing each other's GPU-rendered precision cursor reticles, live box drags, wire previews, and authoritative graph/run actions over one multiplexed binary WebSocket — with zero SaaS avatar stacks, comments, or CRDT complexity.
9. **Crash-safe durability:** Acknowledged work survives `SIGKILL` and host restarts. Fencing tokens prevent late commits; transactional outbox guarantees at-least-once delivery with receiver deduplication; external HTTP/AI effects use explicit retry classification.

### Deliberately Out of Scope for v1

- Multi-tenant SaaS workspaces, 3-tier RBAC permission matrices, invitation emails, OIDC/SAML.
- Distributed multi-node cluster scheduling or external databases (Kafka/Redis/Postgres).
- Arbitrary untrusted user-supplied executable plugins or raw shell-exec boxes.
- Cross-project edges and directed cycles (graphs are strict DAGs in v1).

---

## 2. System Architecture & Repository Layout

```mermaid
flowchart TD
    subgraph Browser["Browser (120fps Spatial Client)"]
        GL["WebGL2 Engine (TS + GLSL 300 es)<br/>SDF Nodes · Bezier Pulses · Peer Reticles · Bloom · Spatial Index"]
        HUD["Thin React HUD<br/>Cmd+K · Inspector · Forms · File Library & Viewer"]
        WS_C["Bidirectional Binary WS Client<br/>Direct GPU Buffer Uploads · Commands · Cursors"]
        WS_C <--> GL
        WS_C -.->|"selected box stream & command acks"| HUD
    end

    subgraph Binary["Single Static Rust Binary: auto"]
        AX["Axum HTTP + Binary WS Hub<br/>/api/* · /ws/* · /f/:token · /p/:token"]
        EMB["Embedded Frontend Assets"]
        CLI["CLI Surface<br/>serve · run · tail · user · export · backup · bench"]
        ENG["Execution Engine (Tokio)<br/>Dispatcher · Per-Box Actors · Timer · Recovery"]
        APPS["8 Built-in Apps<br/>Form · Files & Table · AI Search · AI Prompt · Fetch · jaq · Publish · Timer"]
        VAULT["Secret Vault (XChaCha20-Poly1305)"]
        WRITER["Dedicated Group-Commit SQLite Writer Thread"]
        READER["Lock-Free SQLite Read Pool (WAL)"]
        FS["Immutable File Store<br/>Staging · Reflink Clone · Stream SHA-256 · GC"]

        AX --> EMB
        AX --> ENG
        AX --> READER
        AX --> WRITER
        AX --> FS
        CLI --> ENG
        ENG --> WRITER
        ENG --> READER
        ENG --> APPS
        APPS --> VAULT
        APPS --> FS
    end

    HUD <-->|"REST + Multipart Uploads"| AX
    WS_C <-->|"Bidirectional Binary WS (Telemetry + Presence + Commands)"| AX
    APPS <-->|"rustls HTTP/2 + SSRF Guard"| EXT["External APIs & AI Providers"]
    PUB["Public Clients (/p/:token, /f/:token)"] <--> AX
```

### Cargo & Frontend Workspace Layout

```text
auto-app/
├── Cargo.toml                  # Rust workspace manifest
├── SPEC.md                     # This specification
├── crates/
│   ├── core/                   # Execution semantics, SQLite group-commit store, file store, vault, recovery, TOML codec
│   │   └── src/
│   │       ├── model.rs        # Strongly typed IDs, states, graph structs, schemas
│   │       ├── db/             # Migrations, group-commit writer, read pool, queries
│   │       ├── fs_store.rs     # Staging, single-pass SHA-256, reflink clone, atomic rename, pin-safe GC
│   │       ├── vault.rs        # XChaCha20-Poly1305 secret encryption & log redaction
│   │       ├── engine/         # Dispatcher, per-box supervised actors, outbox, fencing, DAG validation
│   │       ├── timer.rs        # Monotonic + UTC exact schedule engine
│   │       ├── recovery.rs     # Startup reconciliation & consistent online backup/restore
│   │       ├── portable.rs     # Declarative .auto.toml export/import
│   │       └── telemetry.rs    # Lock-free atomic metrics & broadcast binary frame encoder
│   ├── apps/                   # BoxApp trait + all 8 built-in app implementations
│   │   └── src/
│   │       ├── registry.rs     # BoxApp trait, StreamEvent, PortSchema, template resolver
│   │       ├── input_form.rs   # Source & HITL Input Form (file-type agnostic uploads)
│   │       ├── asset_table.rs  # Curated arbitrary files + structured lookup table source
│   │       ├── ai_search.rs    # Pluggable AI Web Search (OpenAI, xAI, Anthropic, Perplexity, Exa, Tavily)
│   │       ├── ai_prompt.rs    # Streaming LLM Transform (cloud + local OpenAI-compatible, multimodal)
│   │       ├── fetch_data.rs   # Streaming HTTP with SSRF IP-pinning & pagination
│   │       ├── transform.rs    # Native in-process SIMD jaq engine + preview
│   │       ├── publish.rs      # Zero-copy reflink versioned/stable/directory publication + manifest output
│   │       └── timer_app.rs    # Timer source contract
│   └── server/                 # Axum API, bidirectional WS hub, /f/:token, /p/:token, auth, CLI, embedded UI
│       └── src/
│           ├── main.rs         # CLI parser (clap) + command dispatch
│           ├── api/            # REST handlers, multipart streaming uploads, capability routes
│           ├── ws.rs           # Bidirectional binary WS hub (telemetry, ephemeral presence, commands)
│           ├── auth.rs         # Argon2id sessions, CSRF, scoped Bearer tokens
│           ├── bench.rs        # Built-in bare-metal benchmark suite (`auto bench`)
│           └── assets.rs       # rust-embed compiled web bundle
└── web/                        # TypeScript + Vite frontend (compiled into binary)
    └── src/
        ├── engine/             # Pure WebGL2 spatial engine (ZERO React imports)
        │   ├── renderer.ts     # Multi-pass WebGL2 pipeline + Kawase bloom + peer reticles
        │   ├── shaders/        # GLSL 300 es (.vert/.frag): grid, edge, node_sdf, reticle, text, bloom
        │   ├── buffers.ts      # Struct-of-arrays instance buffers + binary WS direct writer
        │   ├── peers.ts        # 120fps GPU-interpolated peer cursors, selections, live drag/wire previews
        │   ├── text_atlas.ts   # High-DPI dynamic shelf-packed glyph/label atlas
        │   ├── camera.ts       # Spring-damped pan/zoom + semantic LOD
        │   ├── spatial.ts      # Flat spatial hash / R-tree hit testing & marquee select
        │   └── controller.ts   # Input state machine (drag, port wiring, snap guides, undo/redo)
        ├── hud/                # Thin React 19 floating overlay
        │   ├── TopBar.tsx      # Minimal floating monochrome telemetry bar + quiet peer indicator
        │   ├── CommandPalette.tsx # Cmd+K Raycast-style palette
        │   ├── Inspector.tsx   # Configure / Stream / Files / History drawer
        │   ├── AssetTableEditor.tsx # Drag-and-drop file manager + lookup table editor
        │   ├── FormModal.tsx   # Quick-run & HITL form renderer
        │   ├── FilePreview.tsx # Virtualized file-type agnostic viewer (Image/JSON/MD/CSV/PDF/Audio/Video/Hex)
        │   └── ActivityDrawer.tsx # Collapsible live event & trace tail
        └── public_form/        # Standalone ultra-minimal /f/:token submission page
```

### Runtime Concurrency & Actor Model

Instead of BEAM processes, `auto` achieves fault-isolated concurrency with native Rust overhead:

- **Tokio multi-threaded async runtime** pinned across available cores for HTTP/WS I/O, timers, and actor coordination.
- **Per-box supervised coordinator tasks:** Spawned lazily on first trigger for a box via a `DashMap<BoxId, BoxActorHandle>`. Each coordinator serializes active attempts for its box, enforces FIFO or `coalesce` queuing, holds the active `CancellationToken`, and reconstructs cleanly from SQLite on restart.
- **Panic isolation:** Every app execution runs inside a supervised task with `FutureExt::catch_unwind`; a panic converts into a structured `AttemptOutcome::Failed { code: "internal_panic", .. }` and never tears down the host process or sibling boxes.
- **Dedicated CPU pool (`rayon` / `spawn_blocking`):** Bounded to `max(1, physical_cores - 2)` threads for synchronous CPU work (`jaq` evaluation, Argon2id hashing, zstd compression) so Tokio's async I/O schedulers stay sub-millisecond responsive.
- **Dedicated single-writer SQLite OS thread:** Owns the sole WAL write connection and executes group-committed batches with zero async-lock contention.

---

## 3. Execution Semantics (Implementation Contract)

Product labels, database constraints, engine code, UI states, and tests must agree strictly with this contract.

### 3.1 Canonical Terminology

- **Trigger:** Durable request for one box to execute, originating from a user (`manual`), public form (`form_submit`), `timer`, or upstream success (`upstream`).
- **Execution:** One logical invocation of a box, with pinned configuration revision and pinned input snapshot.
- **Attempt:** One physical try of an execution. Retries increment `attempt_no` under the same `execution_id`.
- **Generation:** An immutable committed set of zero or more output files owned by one box execution.
- **Current generation (`current_generation_id`):** The box's visible active output; cleared atomically when a new execution starts.
- **Last successful generation (`last_success_generation_id`):** Most recent committed successful generation; preserved across running/failed/cancelled states for provenance, history, and existing pinned readers.
- **Input snapshot:** Ordered immutable references `(edge_id, edge_alias, port_alias, source_generation_id, file_id, ordinal)` pinned before execution starts.
- **Live stream:** Ephemeral real-time output emitted by an active attempt (AI tokens, search queries, URLs fetched, HTTP progress bytes). Never triggers downstream boxes; discarded or summarized on commit.
- **Causation ID:** Event/trigger ID that directly caused this trigger.
- **Trace ID:** Diagnostic correlation ID inherited across downstream pushes; grants no barrier or workflow completion semantics.

### 3.2 Execution State Machine

```text
                    ┌──────────────────┐
                    │ trigger accepted │
                    └────────┬─────────┘
                             │
           ┌─────────────────┼─────────────────┐
           ▼                 ▼                 ▼
   (missing upstream)  (inputs ready)    (box busy)
           │                 │                 │
           ▼                 │                 ▼
   ┌───────────────┐         │          ┌────────────┐
   │waiting_inputs │─────────┼─────────▶│   queued   │
   └───────┬───────┘ (ready) │          └─────┬──────┘
           │                 │                │ (box free + lease claimed)
       (deadline)            ▼                ▼
           │            ┌──────────────────────────┐
           ▼            │  (HITL Input Form box?)  │
      ┌─────────┐       └────┬────────────────┬────┘
      │ expired │       (yes)│                │(no)
      └─────────┘            ▼                ▼
                     ┌───────────────┐  ┌───────────┐
                     │ waiting_human │  │  running  │
                     └───────┬───────┘  └─────┬─────┘
                             │                │
                    (user submits)     ┌──────┼──────┬──────────┐
                             │         ▼      ▼      ▼          ▼
                             └───▶ succeeded failed cancelled (retryable → queued)
```

Exact state semantics:
- **`waiting_inputs`:** Trigger accepted, triggering edge pinned, waiting for other required data edges to have a committed current generation. Does not reserve a worker. Subject to configurable `wait_deadline` (default 1 hour) → `expired`.
- **`queued`:** All required inputs pinned (or will pin at start for manual/source boxes); waiting in the box's bounded queue (FIFO or `coalesce`). Does not clear `current_generation_id` yet.
- **`waiting_human`:** Used exclusively by `input_form` boxes with incoming data edges. Upstream inputs are pinned and visible in the form inspector / capability URL; does not reserve a worker; clears `current_generation_id` only when submitted or configured to hold until submission. Can be submitted (commits generation → `succeeded`) or rejected/cancelled (`cancelled`).
- **`running`:** Active attempt holds a monotonic `fence` and lease. `current_generation_id` was cleared atomically at start. Live stream events may emit.
- **`succeeded`:** New generation committed atomically with outgoing outbox notifications; `current_generation_id` and `last_success_generation_id` updated.
- **`failed`:** Terminal failure after policy retries exhausted (or non-retryable error). `current_generation_id` stays `NULL`; no downstream notifications emitted.
- **`cancelled`:** Explicitly cancelled by operator. Persisted before signalling worker; fencing prevents late commit. `current_generation_id` stays `NULL`.

### 3.3 Manual Run & Exact-Input Retry

1. Client sends `POST /api/boxes/:id/runs` with `Idempotency-Key`, `expected_config_rev`, and optional `form_payload` (for `input_form`).
2. Server checks auth, rate/capacity watermarks, and box config revision.
3. Inside one group-committed SQLite transaction: validate config, capture current committed generations from all required upstream data edges (if any), insert `triggers`, `executions`, `execution_inputs`, and `events(run.requested)`.
4. Return `202 Accepted` with `execution_id` and queue position **only after the commit completes**.
5. If required upstream inputs are missing, return `422 Unprocessable Entity` listing missing input ports without clearing outputs or creating an execution.
6. When the box coordinator starts the execution: atomically increment `boxes.fence`, create `attempts` row with `(boot_id, lease_expires_at, fence)`, clear `boxes.current_generation_id = NULL`, and transition execution to `running`.
7. Attempt executes strictly against pinned `execution_inputs` — upstream reruns mid-flight never mutate its inputs.
8. On success: atomic staging → rename → single SQLite commit verifying `boxes.fence == attempt.fence`, inserting `generations`, `files`, updating `current_generation_id` and `last_success_generation_id`, marking execution `succeeded`, appending `events(execution.succeeded)`, and inserting `outbox` rows for all enabled outgoing edges.
9. Dispatcher immediately wakes downstream box actors in-process (< 500 µs) while the durable `outbox` guarantees delivery across crashes.

**Retry Exact Inputs (`POST /api/executions/:id/retry`):** Re-runs using the prior execution's retained `execution_inputs` and `config_version_id`. Fails cleanly with `409 Conflict` if any referenced input generation's bytes have been garbage-collected. Never triggers upstream boxes.

### 3.4 Clearing, Failure, Empty Success & Cancellation

- **Clearing:** While `running`, the box's current file view is empty and the UI displays progress/live stream. Prior output remains inspectable under **History** (and `last_success_generation_id`).
- **Empty success:** A box may legitimately succeed with 0 files (e.g., a `jaq` filter emitting no matches). It commits an empty generation and pushes downstream; a downstream box whose input port requires `min_files >= 1` fails validation explicitly rather than hanging.
- **Cancellation:** `POST /api/executions/:id/cancel` marks cancellation durably in SQLite first, increments `boxes.fence`, then fires the actor's `CancellationToken` (aborting HTTP streams, AI SSE streams, or cooperative `jaq` evaluation). Even if a worker finishes concurrently, its commit transaction checks `WHERE id = ? AND fence = ?` and aborts cleanly.

### 3.5 Edges, Ports, Fan-Out & Fan-In

- **Edge kinds:**
  - `data`: Carries `source_generation_id` and pushes downstream on source success. Carries a required per-destination **`alias`** (auto-defaulting to the source box's slugified name, e.g. `infiniti_assets`, `infiniti_offers`, unique per destination box) plus optional simple glob (`filename_filter`) and media-type prefix (`media_type_filter`, e.g. `application/json`, `text/*`).
  - `trigger`: Carries signal metadata (e.g., timer tick instant, causation); contributes zero files.
- **Deterministic file ordering:** `(edge.ordinal ASC, file.ordinal ASC)`. Display filenames never affect identity. Multi-input downstream apps address incoming files unambiguously by `(edge.alias, display_name)`.
- **Fan-out:** One committed success emits one `outbox` row per enabled outgoing edge captured at commit time. Sibling downstream boxes execute independently; one sibling's failure never cancels another or rolls back the source.
- **Fan-in policies (per box):**
  - **`fifo` (default):** Each incoming trigger pins the triggering edge's exact event generation plus current committed generations of other required data edges. Missing required edges put the trigger in `waiting_inputs` (reevaluated whenever any missing upstream commits). Diamonds `A → B/C → D` may intentionally fire `D` twice with mixed ages; source generation timestamps are surfaced in the inspector.
  - **`coalesce`:** Replaces any unstarted `queued` / `waiting_inputs` triggers on the box with a single newly captured snapshot, logging superseded trigger IDs in `events`. Active `running` attempts are untouched. Ideal for rapid-fire state refresh pipelines.
- **DAG invariant:** Graph mutations run an in-memory Kahn/DFS cycle check across both `data` and `trigger` edges and reject self-loops and cycles with `422`.

### 3.6 Live Graph Editing Rules

- Box configs are immutable rows in `box_config_versions`; edits bump `boxes.config_rev` and `projects.graph_rev`.
- Already accepted executions retain their pinned `config_version_id` and `execution_inputs`.
- Adding an edge does not retroactively fire past successes; run the destination manually or wait for the next upstream commit.
- Deleting a box soft-tombstones it (`deleted_at`), disables incident edges and timers, cancels queued/waiting triggers, fences active attempts, and hands unpinned generations to GC.

---

## 4. Bare-Metal Performance Engineering

### 4.1 Architectural Decisions for Sub-Millisecond Overhead

1. **Dedicated Single-Writer Group-Commit Thread (`crates/core/src/db/writer.rs`):**
   - SQLite WAL allows unlimited concurrent lock-free readers alongside one writer. Rather than contending on `Mutex<Connection>` from Tokio workers and paying one `fsync` per write, all mutations send a typed `WriteOp` + `oneshot::Sender<Result<T>>` over a bounded lock-free crossbeam channel to a dedicated OS thread.
   - The writer thread drains up to `N` queued operations (default max batch `64` or `500 µs` coalesce window when under load; **0 µs delay** when idle so a single interactive click commits immediately!) inside a single `BEGIN IMMEDIATE ... COMMIT` transaction.
   - Under a 100-way fan-out storm, 64 concurrent box completions pay **one** WAL `fsync` instead of 64, increasing throughput by 20–50x while keeping every acknowledged write 100% crash-durable.

2. **Configurable Durability Tiers:**
   - **`strict` (default for production):** `PRAGMA synchronous = FULL`, `fsync` on staged files + manifest + parent directory rename. Survives sudden kernel panic and host power loss.
   - **`balanced` (opt-in per project or host flag `--durability=balanced`):** `PRAGMA synchronous = NORMAL` (crash-safe against process crash / `SIGKILL`; periodic WAL checkpoint syncs to disk), skips redundant directory `fsync`s. Cuts per-hop latency into the sub-millisecond range for high-frequency local pipelines.
   - Durability mode is always explicitly displayed in the top HUD telemetry bar and never silently downgraded.

3. **Platform-Native Zero-Copy File Operations (`crates/core/src/fs_store.rs`):**
   - **Reflink cloning for `Publish Files`, `Files & Table`, and AI Cache Hits:** Preserves the strict "every live file record owns its own immutable regular file" invariant at **O(1) time and 0 extra disk bytes** on copy-on-write filesystems — updating 1 file in a 100-file library or publishing 50 high-res images takes microseconds:
     - macOS (APFS): `libc::clonefile`
     - Linux (Btrfs / XFS / bcachefs): `ioctl(fd_dst, FICLONE, fd_src)`
     - Linux fallback (ext4 / tmpfs): kernel-space `copy_file_range(2)`
     - Universal fallback: 256 KB buffered stream copy.
   - **Single-pass hardware SHA-256:** `StagingWriter` wraps `BufWriter<File>` with `sha2::Sha256` (auto-dispatched to x86 SHA-NI / ARMv8 Crypto Extensions), computing byte count and digest in the exact same memory pass as writing to disk.
   - **Zero-allocation streaming HTTP serving:** Downloads and `/p/:token` file serving use `tokio::fs::File` with `ReaderStream` / `Range` byte offsets (and `mmap` for bounded fast previews), keeping RSS constant even when streaming multi-gigabyte files.

4. **In-Process Native SIMD JSON Transforms (`jaq`):**
   - Replaces the external Node.js worker pool completely.
   - Compiled `jaq` filter ASTs are cached in a bounded LRU (`(filter_hash) → Arc<Filter>`).
   - Evaluates 10 KB JSON payloads in ~100–400 µs with zero IPC serialization overhead.
   - JSONL mode streams line-by-line from `BufReader` straight to `StagingWriter` with O(record) memory.

5. **Zero-Copy Binary WebSocket Telemetry:**
   - Engine state transitions push fixed-size `#[repr(C)]` structs into a lock-free broadcast ring.
   - The WebSocket hub packs frames at up to 60–120 Hz into compact little-endian binary buffers and sends them to connected browsers, where the WebGL2 engine writes directly into `Float32Array` GPU instance attributes without touching JSON parsing or React state.

### 4.2 Measurable Bare-Metal Targets

Reference host: 8-core modern Linux x86_64/ARM64, 32 GB RAM, local NVMe (or Apple Silicon M-series for macOS dev). Verified via built-in `auto bench`.

| Workload | `strict` Target | `balanced` Target | Measurement Definition |
|---|---|---|---|
| Box Run acknowledgement | p95 < 5 ms | p95 < 1 ms | HTTP receipt → durable SQLite commit (excludes network) |
| Idle successor dispatch | p95 < 1.5 ms | p95 < 400 µs | Source commit → successor attempt start |
| 100-box fan-out completion | < 40 ms total | < 12 ms total | Group-committed empty/small generation fan-out |
| `jaq` 10 KB / 1 MB transform | < 0.5 ms / < 15 ms | < 0.5 ms / < 15 ms | Cached filter eval, file read → staged output |
| Zero-copy Publish clone (1 GB) | < 3 ms | < 2 ms | On reflink-capable FS (APFS / Btrfs / XFS) |
| Metadata read API | p95 < 3 ms | p95 < 2 ms | Authorized paginated project/file read under load |
| Streaming Fetch / Serve RSS | < 8 MB delta | < 8 MB delta | Streaming 1 GB file end-to-end |
| WebGL2 Canvas frame time | < 8.3 ms (120fps) | < 8.3 ms (120fps) | 2,000 boxes, 4,000 edges, 200 live pulses |
| Idle server RSS | < 35 MB | < 35 MB | Server booted, embedded UI loaded, 10 idle projects |
| Cold startup + crash recovery | < 500 ms | < 500 ms | 1,000 queued triggers + 100 interrupted attempts |

### 4.3 Resource Classes, Leases & Backpressure Defaults

All concurrency limits and watermarks are enforced in-process via Tokio semaphores and configurable via CLI flags / `config.toml`:

| Resource Class | Apps | Default Concurrency Limit | Fairness / Scoped Cap |
|---|---|---|---|
| `Io` | `fetch_data` | 32 host-wide | 4 concurrent per target origin |
| `Ai` | `ai_search`, `ai_prompt` | 16 host-wide | 6 concurrent per AI provider |
| `Cpu` | `transform_data` | `max(1, physical_cores - 2)` | Dedicated thread pool; preview runs at lower priority |
| `Fs` | `publish_files`, `asset_table` | 8 host-wide | Bounded I/O concurrency |
| `Signal` | `timer`, `input_form` | Unbounded (sub-ms metadata) | Protected by writer queue watermark |

- **Queue & Admission Watermarks:**
  - Per-box queued trigger cap: `64` (rejects new manual runs with `429 Too Many Requests` / `queue_full` before acknowledgement; already-committed upstream outbox notifications remain pending until capacity frees).
  - Global active + queued trigger watermark: `512` host-wide (pauses new admission and timer ticks while draining existing work).
  - Disk headroom watermark: refuses new runs and flips `/api/health/ready` to `503` if free space on `<data-dir>` falls below `max(1 GB, 5% of volume)` so SQLite and NVMe never hit hard `ENOSPC`.
  - Default max single-file upload size: `256 MB` (`AUTO_MAX_UPLOAD_BYTES`), streamed straight to `staging/` with O(1) RAM.
- **Leases, Heartbeats & Retries:**
  - Active attempts acquire a `30s` lease renewed via batched `10s` heartbeats through the Group-Commit Writer.
  - Default retry policy for transient failures (`429`, `5xx`, network reset, lost lease on safe apps): `3` max attempts with exponential backoff (`1s → 4s → 16s`, ±25% jitter, respecting `Retry-After` capped at `60s`).

---

## 5. File Layout, Durability Protocol & Metadata Schema

### 5.1 On-Disk Layout

Root directory configurable via `--data-dir` / `AUTO_DATA_DIR` (default `/var/lib/auto` on Linux systemd, `./.auto-data` in local dev):

```text
<data-dir>/
├── auto.sqlite3                   # SQLite WAL metadata database
├── auto.sqlite3-wal
├── auto.sqlite3-shm
├── master.key                     # 32-byte vault key (0600) if not provided via AUTO_MASTER_KEY
├── staging/
│   └── <attempt-id>/
│       ├── <file-id>.part
│       └── manifest.json          # Recovery manifest: file IDs, sizes, SHA-256, attempt, fence
├── drafts/
│   └── <box-id>/
│       └── <draft-id>.part        # Uncommitted staged uploads for `asset_table` prior to atomic commit
├── store/
│   └── <project-id>/
│       └── <box-id>/
│           └── <generation-id>/
│               ├── <file-id>.data # Immutable regular file (0444 after commit)
│               └── manifest.json
└── backups/
    └── <backup-id>/
```

All physical path components are generated strictly from validated ULIDs (`[0-9A-HJKMNP-TV-Z]{26}`). User-supplied display filenames and media types live exclusively in SQLite metadata and HTTP headers — path traversal and symlink escape are structurally impossible.

### 5.2 Cross-FS/DB Atomic Commit Protocol

1. Worker writes output bytes into `staging/<attempt-id>/<file-id>.part` through `StagingWriter`, enforcing per-file and per-project byte/count quotas while computing SHA-256 in a single pass.
2. On completion, close files, write `staging/<attempt-id>/manifest.json` containing `(project_id, box_id, execution_id, attempt_id, fence, generation_id, files[])`. In `strict` mode, `sync_data()` each file, `sync_all()` manifest and staging directory.
3. Atomically `rename("staging/<attempt-id>", "store/<project-id>/<box-id>/<generation-id>")` (guaranteed same filesystem). In `strict` mode, `fsync()` the parent `<box-id>` directory.
4. Submit `WriteOp::CommitGeneration` to the Group-Commit SQLite Writer. Inside the transaction:
   - Verify `SELECT fence FROM boxes WHERE id = ?` equals `attempt.fence` and execution is still `running`.
   - Insert `generations` and `files` rows.
   - Update `boxes SET current_generation_id = ?, last_success_generation_id = ?`.
   - Update `executions SET state = 'succeeded', finished_at = ?` and `attempts` timings/AI telemetry.
   - Insert `events(execution.succeeded)`.
   - Insert `outbox` rows for each enabled outgoing edge.
   - If `publish_files` app, atomically update `capabilities` slot pointers in the same transaction.
5. Only after the SQLite transaction commits: emit binary WS `NODE_STATE_BATCH` + `EDGE_PULSE` frames and wake downstream actors.

**Crash recovery invariants:**
- Crash before Step 4 commit → unreferenced directory in `staging/` or `store/`; startup reconciler removes orphan directories whose `generation_id` is absent from SQLite.
- Crash after Step 4 commit → committed SQLite row points to already-durable immutable bytes; startup reconciler resumes undelivered `outbox` rows.
- Missing/corrupt bytes for a committed generation → mark `generations.lifecycle = 'corrupt'`, block consumers, emit integrity alert event.

### 5.3 Pin-Safe Garbage Collection

- Explicit pins live in `file_pins` (held by `execution_input`, `capability`, or `backup`).
- Retention policy keeps `current_generation_id`, `last_success_generation_id`, any pinned generation, and additional generations within the project retention window (default 7 days) and disk quota.
- Collector claims unreferenced expired generations transactionally (`UPDATE generations SET lifecycle = 'deleting' WHERE ... AND NOT EXISTS (SELECT 1 FROM file_pins ...)`). New pin creation rejects any generation where `lifecycle != 'committed'`. Collector then unlinks files on disk and marks `lifecycle = 'purged'` while preserving historical metadata (`files` rows remain visible in History labeled *"payload purged"*).

### 5.4 Streamlined SQLite Schema

PRAGMAs applied on every connection:
```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -65536;    -- 64 MB page cache
PRAGMA mmap_size = 268435456;  -- 256 MB mmap for fast reads
-- synchronous = FULL (strict) or NORMAL (balanced)
```

22 focused, normalized tables (no SaaS RBAC/invitation bloat):

| Table | Essential Columns & Role |
|---|---|
| `system_state` | `key` (PK), `value_json`, `updated_at` — durable host flags (`restored_paused`, `boot_id`, `vault_key_version`, `schema_rev`) |
| `users` | `id`, `username` (unique), `password_hash` (Argon2id), `created_at`, `disabled_at` |
| `sessions` | `token_hash` (PK), `user_id`, `kind` (`cookie` \| `api_token`), `label`, `expires_at`, `revoked_at` |
| `projects` | `id` (ULID), `name`, `slug` (unique), `graph_rev`, `durability_override`, `retention_days`, `disk_quota_bytes`, `created_at`, `archived_at` |
| `boxes` | `id` (ULID), `project_id`, `name`, `app_id`, `app_version`, `config_rev`, `current_config_id`, `pos_x`, `pos_y`, `enabled`, `fan_in_policy` (`fifo` \| `coalesce`), `current_generation_id`, `last_success_generation_id`, `fence`, `deleted_at` |
| `box_config_versions` | `id` (ULID), `box_id`, `revision`, `config_json`, `created_at` |
| `edges` | `id` (ULID), `project_id`, `source_box_id`, `source_port`, `dest_box_id`, `dest_port`, `alias` (unique per active `dest_box_id`), `kind` (`data` \| `trigger`), `ordinal`, `filename_filter`, `media_type_filter`, `enabled`, `deleted_at` |
| `asset_drafts` | `id` (ULID), `box_id`, `display_name`, `op` (`upsert` \| `delete`), `media_type`, `byte_size`, `sha256`, `rel_path`, `meta_json`, `uploaded_by`, `created_at` — staged `asset_table` mutations before atomic generation commit |
| `triggers` | `id` (ULID), `project_id`, `box_id`, `cause` (`manual` \| `upstream` \| `timer` \| `form_submit`), `source_event_id`, `edge_id`, `source_generation_id`, `dedupe_key` (unique), `idempotency_key`, `trace_id`, `causation_id`, `payload_json`, `state`, `wait_deadline_at`, `created_at` |
| `executions` | `id` (ULID), `project_id`, `box_id`, `trigger_id`, `config_version_id`, `state`, `trace_id`, `causation_id`, `queued_at`, `started_at`, `finished_at`, `error_code`, `error_detail` |
| `execution_inputs` | `execution_id`, `edge_id`, `edge_alias`, `port_alias`, `source_generation_id`, `file_id`, `ordinal` |
| `attempts` | `id` (ULID), `execution_id`, `attempt_no`, `boot_id`, `fence`, `lease_expires_at`, `started_at`, `finished_at`, `duration_us`, `state`, `error_code`, `error_detail`, `tokens_in`, `tokens_out`, `search_calls`, `cost_microusd`, `cache_hit` |
| `generations` | `id` (ULID), `project_id`, `box_id`, `execution_id`, `gen_seq` (per-box monotonic int), `file_count`, `total_bytes`, `rel_path`, `manifest_sha256`, `lifecycle` (`committed` \| `deleting` \| `purged` \| `corrupt`), `created_at` |
| `files` | `id` (ULID), `generation_id`, `box_id`, `ordinal`, `display_name`, `media_type`, `byte_size`, `sha256`, `rel_path`, `meta_json` (optional type-specific metadata e.g. image `width`/`height`) |
| `outbox` | `id` (ULID), `project_id`, `source_event_id`, `source_box_id`, `source_generation_id`, `edge_id`, `dest_box_id`, `dedupe_key` (unique), `state` (`pending` \| `delivered` \| `suppressed`), `attempts`, `next_attempt_at`, `created_at` |
| `timer_schedules` | `box_id` (PK), `schedule_version`, `interval_ms`, `offset_ms`, `anchor_utc_ms`, `misfire_policy` (`coalesce` \| `skip` \| `bounded_replay`), `max_replay`, `next_due_ms`, `enabled` |
| `timer_ticks` | `box_id`, `schedule_version`, `scheduled_at_ms`, `actual_at_ms`, `missed_count`, `disposition` — UNIQUE `(box_id, schedule_version, scheduled_at_ms)` |
| `capabilities` | `id` (ULID), `project_id`, `box_id`, `kind` (`publish_versioned` \| `publish_stable` \| `publish_directory` \| `public_form`), `token_hash` (unique, hot-path lookup), `token_ciphertext`, `token_nonce`, `key_version` (vault-encrypted so `publish_files` can emit `manifest.json` URLs without plaintext DB storage), `slots_json` (slot/filename → `{generation_id, file_id}`), `max_uses`, `use_count`, `expires_at`, `revoked_at`, `created_at` |
| `secrets` | `id` (ULID), `project_id` (nullable = global), `name`, `ciphertext`, `nonce`, `key_version`, `created_at`, `updated_at` — UNIQUE `(COALESCE(project_id, ''), name)` |
| `events` | `seq` (INTEGER PK AUTOINCREMENT), `project_id`, `box_id`, `execution_id`, `attempt_id`, `actor_user_id` (nullable for timers/public), `event_type`, `trace_id`, `causation_id`, `detail_json`, `created_at_ms` |
| `file_pins` | `generation_id`, `holder_kind` (`execution` \| `capability` \| `backup`), `holder_id`, `created_at` — PK `(generation_id, holder_kind, holder_id)` |
| `ai_cache` | `cache_key` (SHA-256 of app+config+inputs, PK), `box_id`, `generation_id`, `expires_at_ms`, `created_at_ms` |

Primary hot-path indexes:
- `idx_executions_box_state` on `executions(box_id, state, queued_at)`
- `idx_outbox_pending` on `outbox(state, next_attempt_at) WHERE state = 'pending'`
- `idx_timer_due` on `timer_schedules(enabled, next_due_ms) WHERE enabled = 1`
- `idx_events_project_seq` on `events(project_id, seq DESC)`
- `idx_generations_box_seq` on `generations(box_id, gen_seq DESC)`
- `idx_files_gen_ord` on `files(generation_id, ordinal)`

---

## 6. Built-in Apps Specification (8 Complete Apps)

### 6.1 Common `BoxApp` Rust Trait Contract

```rust
#[async_trait]
pub trait BoxApp: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u32;
    fn resource_class(&self) -> ResourceClass; // Io | Cpu | Ai | Fs | Signal
    fn ports(&self) -> PortSpec;
    fn config_schema(&self) -> serde_json::Value; // Drives HUD inspector + validation
    fn validate_config(&self, raw: &serde_json::Value) -> Result<ValidatedConfig, ValidationError>;
    fn retry_policy(&self, config: &ValidatedConfig, err: &AppError) -> RetryDecision;

    async fn execute(&self, ctx: ExecutionContext<'_>) -> Result<AppOutput, AppError>;
}
```

`ExecutionContext` provides:
- `config`: validated immutable config
- `inputs`: read-only handles to pinned upstream files (metadata + streaming `File` reader)
- `trigger`: trigger metadata (cause, scheduled time, form submission JSON)
- `secrets`: scoped `SecretResolver` (decrypts referenced secret names; registers values with redactor)
- `staging`: `StagingWriter` (enforces byte/file quotas, computes SHA-256 on the fly)
- `stream`: `AttemptStreamTx` (emits ephemeral live chunks: `Progress`, `TokenDelta`, `SearchQuery`, `SearchUrl`, `LogLine`)
- `cancel`: `CancellationToken`

Apps **never** mutate another box, write directly to SQLite, or send graph notifications. The engine owns commits, outbox emission, caching, telemetry, and retries.

**Constrained Templating (`{{...}}`):** Available in `ai_search`, `ai_prompt`, and `fetch_data`. Supports deterministic path lookups over upstream JSON files (`{{inputs.<edge_alias>.<filename>.<path>}}`, with shorthand `{{inputs.<field>}}` when there is a single upstream JSON document), raw text file insertion (`{{file.<edge_alias>.<filename>}}` or `{{file.<filename>}}`), secret interpolation (`{{secret.<NAME>}}` in headers), and trigger metadata (`{{trigger.scheduled_at}}`). No arbitrary code evaluation.

#### Built-in App Port Compatibility Matrix

| App ID | Input Ports (kind) | Output Ports (kind) | Notes |
|---|---|---|---|
| `input_form` | `in` (`data`, optional, 0..N), `trigger` (`trigger`, optional) | `out` (`data`: `input.json` + uploaded files) | 0 data inputs → Source mode; ≥ 1 data input → HITL (`waiting_human`) mode |
| `asset_table` | `trigger` (`trigger`, optional) | `out` (`data`: managed files + `table.json`) | Source library; arbitrary file types |
| `ai_search` | `in` (`data`, optional, 0..N), `trigger` (`trigger`, optional) | `out` (`data`: `result.json`, `synthesis.md`, `sources.json`) | Runs standalone or templated from upstream inputs |
| `ai_prompt` | `in` (`data`, optional, 0..N), `trigger` (`trigger`, optional) | `out` (`data`: `output.md` \| `output.json` \| custom) | Text, JSON, CSV, or multimodal `image/*` & `application/pdf` |
| `fetch_data` | `in` (`data`, optional, 0..N), `trigger` (`trigger`, optional) | `out` (`data`: streamed response file(s)) | Templated URL/headers/body from upstream inputs |
| `transform_data` | `in` (`data`, required, 1..N) | `out` (`data`: `.json` \| `.jsonl` \| raw text) | Multi-input joins keyed by `edge.alias` |
| `publish_files` | `in` (`data`, required, 1..N) | `manifest` (`data`: `manifest.json` + optional passthroughs) | Exposes files at `/p/:token`; composable downstream |
| `timer` | *(none)* | `tick` (`trigger`: signal only) | Pure UTC schedule signal source |

---

### 6.2 App 1: `input_form` (Input Form — Source & Human-in-the-Loop)

Gathers typed user input and arbitrary file uploads directly into the flow without breaking the local-push architecture.

- **Config Schema:**
  - `title`, `description`, `submit_label`
  - `fields[]`: `{ name, label, type, required, default, placeholder, options[], accept_mime[], max_bytes }`
    - Supported field types: `text`, `textarea` (multiline prompt/markdown), `number`, `select`, `multiselect`, `boolean`, `url`, `json`, `file` (single or multiple uploads — **file-type agnostic** by default, accepting images, PDFs, CSVs, audio, video, archives, or any binary file with optional `accept_mime[]` constraint).
  - `public_form`: optional `{ enabled, max_submissions, expires_at, rate_limit_per_min }` backed by a `/f/:token` row in `capabilities`.
  - `hitl_review_files`: boolean (when incoming data edges exist, render pinned upstream files alongside the form fields for review/editing).
- **Two Modes (determined automatically by graph topology):**
  1. **Source Mode (0 incoming data edges):**
     - Triggered via in-canvas Quick Run (`Cmd+Enter`), Inspector Form tab, CLI (`auto run proj form --input topic="fusion" --file photo=./qx60.webp`), or standalone public URL `/f/:token`.
     - Validates fields, streams uploaded files directly into `StagingWriter`, writes `input.json` (typed JSON object of all field values + uploaded file references + submission metadata) alongside each uploaded file as immutable sibling files in the same generation, commits immediately, and pushes downstream.
  2. **Human-in-the-Loop Mode (≥ 1 incoming data edges):**
     - Upstream push pins the incoming generation(s) and transitions execution to `waiting_human`.
     - The box illuminates with an amber beacon in WebGL2 and shows a badge count of pending reviews.
     - Operator (or authorized `/f/:token` reviewer) inspects the pinned upstream files (e.g., an AI-drafted report or scraped feed) right beside the form, optionally edits pre-filled fields or approves/rejects:
       - **Submit:** Writes `input.json` + uploaded files (and optionally passes through selected upstream files via zero-copy clone), transitions to `succeeded`, and pushes downstream.
       - **Reject / Cancel:** Transitions execution to `cancelled`; downstream never fires.

---

### 6.3 App 2: `asset_table` (Files & Table — File-Type Agnostic Asset Library & Lookup Table)

A curated, persistent file library paired with an optional structured lookup table. Completely **file-type agnostic** — works identically for images (PNG, JPEG, WebP, AVIF), PDFs, CSVs, videos, audio clips, fonts, JSON fixtures, or any arbitrary binary files.

- **Config Schema:**
  - `columns[]`: `{ name, label, type: "text" | "number" | "boolean" | "json" | "file_ref", required }`
  - `rows[]`: structured records where `file_ref` columns point to a managed file by stable filename (e.g., `{ "model": "QX60", "trim": "Luxe", "hero_asset": "qx60-luxe.webp", "brochure": "qx60-spec.pdf" }`).
  - `table_filename`: default `"table.json"` (emitted alongside all uploaded files).
- **Draft Staging & Atomic Batch Commit (Zero Downstream Storms):**
  - Uploading 20 files via drag-and-drop must **not** trigger 20 redundant downstream runs.
  - Operators upload, replace, or mark files for deletion via multipart HTTP streaming (`POST /api/boxes/:id/assets`, `DELETE /api/boxes/:id/assets/:name`), which writes into `drafts/<box-id>/` and records pending rows in `asset_drafts` (with optional `?commit=true` for single-shot CLI/API updates).
  - Clicking **Commit & Push** (or running the box) executes one atomic generation commit that:
    1. **Zero-copy reflink-clones** every unchanged file from the previous generation in microseconds at 0 extra disk bytes;
    2. Promotes staged `asset_drafts` uploads and applies staged deletions;
    3. Emits `table.json` (structured rows with resolved `filename`, `media_type`, `byte_size`, `sha256`, and optional type metadata such as image dimensions);
    4. Clears `asset_drafts` and pushes downstream exactly once.
  - **Inspector UX:** Minimal split view with drag-and-drop file grid/list (inline thumbnails for images, clean type badges + sizes for PDFs/video/data/arbitrary files, pending-draft badge), a fast keyboard-navigable lookup table with dropdown `file_ref` pickers, and a `Commit & Push` action.
  - **Composability:** Downstream boxes can either consume the raw files directly (e.g., `ai_prompt` reading images/PDFs, `transform_data` reading `table.json`) or wire `asset_table → publish_files → transform_data` so files exist as real immutable files in the flow while appearing as live `https://...` URLs inside generated feeds.

---

### 6.4 App 3: `ai_search` (AI-Powered Web Search)

First-class AI web search usable directly as an entry input or driven dynamically by upstream boxes (`Input Form` / `Fetch Data` / `Timer`).

- **Pluggable Providers (via Secret Vault API keys):**
  - `openai` — OpenAI Responses API with native `web_search` tool (`gpt-4o`, `gpt-5` family, `o4-mini`, etc.)
  - `xai` — xAI Grok API with native Live Search (`grok-3`, `grok-4` family)
  - `anthropic` — Anthropic Messages API with native `web_search` server tool (`claude-sonnet`, `claude-opus`)
  - `perplexity` — Perplexity `sonar` / `sonar-pro` / `sonar-deep-research`
  - `exa` — Exa neural search + content extraction (paired with optional synthesis model)
  - `tavily` — Tavily search + answer extraction
- **Config Schema:**
  - `provider`, `model`, `api_key_secret`
  - `query_template` (supports `{{inputs...}}`), `system_prompt`
  - `search_depth` (`fast` \| `balanced` \| `deep`), `max_sources` (default 10), `recency` (`any` \| `day` \| `week` \| `month`), `include_domains[]`, `exclude_domains[]`
  - `output_schema` (optional JSON Schema — forces structured extraction into `result.json`)
  - `cache_ttl_seconds` (optional input-hash TTL cache in `ai_cache`; default `0` = off)
  - `timeout_seconds` (default 120)
- **Live Ephemeral Streaming:**
  - Streams provider SSE events straight to `AttemptStreamTx`:
    - `SearchQuery("solid state battery energy density 2026")`
    - `SearchUrl("https://...")`
    - `TokenDelta("...")`
  - Node perimeter renders a subtle violet-white shimmer on the WebGL2 canvas while streaming; Inspector Stream tab displays live queries, sources found, and streaming synthesis.
- **Committed Multi-File Generation (always deterministic & composable):**
  1. `result.json` — Structured output validated against `output_schema` (or default `{ query, answer, key_facts[], confidence, generated_at }`).
  2. `synthesis.md` — Clean markdown synthesis with inline numbered citations `[1]`, `[2]`.
  3. `sources.json` — Normalized array `[{ index, title, url, domain, snippet, published_at, fetched_at }]`.
- **Telemetry & Guardrails:**
  - Records `tokens_in`, `tokens_out`, `search_calls`, `cost_microusd`, and `cache_hit` on `attempts`. Cost estimation uses an embedded, config-overridable model pricing table (`[pricing]` in `config.toml`); custom/local models without pricing entries cleanly record `cost_microusd = 0`.
  - On cache hit (matching SHA-256 of `(provider, model, resolved_query, system_prompt, output_schema, search_params)` within TTL), clones cached generation via zero-copy reflink in < 1 ms at $0 cost and marks `cache_hit = true`.
  - Retries HTTP 429 / 5xx / transient timeouts with exponential backoff + `Retry-After`; never retries invalid API key / schema errors.

---

### 6.5 App 4: `ai_prompt` (AI Transform / Synthesis)

Turns upstream files (text, JSON, Markdown, CSV, images, PDFs) into structured JSON, refined markdown, code, or classifications.

- **Providers:** `openai`, `anthropic`, `xai`, plus **`openai_compatible`** (base URL configurable for local Ollama, vLLM, llama.cpp, or LM Studio — true bare-metal local inference).
- **Config Schema:**
  - `provider`, `base_url` (for `openai_compatible`), `model`, `api_key_secret`
  - `system_prompt`, `user_prompt_template` (supports `{{inputs...}}` and `{{file.<name>}}`)
  - `attach_inputs`: `inline_text` \| `selected_files` \| `multimodal_auto` \| `none` (automatically encodes supported `image/*` / `application/pdf` inputs as provider multimodal blocks when enabled, with explicit token/byte caps so a 500 MB file never explodes context)
  - `output_mode`: `markdown` (`output.md`) \| `json_schema` (`output.json`, strictly validated against user JSON Schema) \| `raw` (custom filename + media type)
  - `temperature`, `max_output_tokens`, `cache_ttl_seconds`, `timeout_seconds`
- **Behavior:** Live token streaming to UI, atomic commit on validated completion, token/cost accounting, optional TTL cache.

---

### 6.6 App 5: `fetch_data` (Streaming HTTP Fetch)

- **Config Schema:** `url_template`, `method` (`GET`/`POST`/`PUT`/`PATCH`/`DELETE`), `headers[]` (with secret interpolation `{{secret.MY_KEY}}`), `body_template`, `output_filename`, `connect_timeout_ms`, `ttfb_timeout_ms`, `idle_timeout_ms`, `total_timeout_ms`, `max_bytes` (default 256 MB), `max_redirects` (default 5), `allow_status_codes` (default `200..299`), optional `pagination` (`none` \| `next_link_header` \| `json_cursor` with `max_pages`), `retry_mutating` (boolean, default `false`).
- **Execution:**
  - Uses pooled `reqwest` (`rustls-tls`) with a custom **SSRF-safe DNS resolver**: resolves host → validates every returned IPv4/IPv6 address against blocked CIDRs (`127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `::1`, `fc00::/7`, `fe80::/10`) unless explicitly allowlisted in host config → pins the validated IP on the TCP connection so DNS rebinding is impossible. Re-validates every HTTP redirect hop.
  - Streams response chunks directly into `StagingWriter` with decompression expansion limits (blocks gzip/brotli bombs) and live byte-progress reporting.
  - Commits paginated batches atomically only after all pages succeed.

---

### 6.7 App 6: `transform_data` (Native SIMD `jaq` Transform)

- **Engine:** Embedded pure Rust `jaq` (`jq` 1.7-compatible expression language) with LRU-cached compiled filters.
- **Modes:**
  - `per_file`: Evaluates expression once per input JSON file → one output file per input.
  - `collection`: Builds an edge-aliased object `{ "<edge_alias>": { "<filename>": <parsed_json>, ... }, ... }` across all pinned JSON inputs (allowing clean, collision-free multi-input joins such as `.infiniti_offers["result.json"]` joined against `.infiniti_assets["table.json"]` and `.infiniti_assets["manifest.json"]`) → one output document (bounded total input size, default 64 MB).
  - `jsonl_stream`: Reads input line-by-line, evaluates expression independently per JSON record, streams non-empty results to output `.jsonl` with O(record) memory.
- **Output Formats (`output_format` + `output_filename` + `output_media_type`):**
  - `json` (default): Valid JSON document (`output.json`).
  - `jsonl`: Newline-delimited JSON records (`output.jsonl`).
  - `raw_text` (`jq -r` semantics): Writes emitted strings directly without JSON quoting — enabling native generation of **CSV, TSV, XML, RSS, HTML, or Markdown feeds** (e.g., `offer-feed.csv` or `offer-feed.xml`) in a few lines of `jaq` without a separate template engine.
- **Semantics & Limits:**
  - Empty iterator emits no file (or skips line in `jsonl_stream`) and logs count; explicit `null` emits JSON `null`.
  - Cooperative step/execution-time budget (default 5s per file, configurable) aborts pathological expressions cleanly without affecting other workers.
- **Live Preview (`POST /api/boxes/:id/preview`):** Evaluates draft expression on the low-priority CPU pool against current upstream generation sample (or pasted sample JSON), returning formatted output + microsecond execution timing without committing files or triggering downstream boxes.

---

### 6.8 App 7: `publish_files` (Composable Zero-Copy Public Capability Publisher)

Publishes any file type over clean capability URLs **and** exposes a composable `manifest` output port so downstream boxes (`Transform`, `AI Prompt`, etc.) can embed live absolute URLs into feeds, catalogs, or reports.

- **Config Schema:**
  - `mode`:
    - `directory` — Publishes every matching file in the incoming generation cleanly at `<AUTO_PUBLIC_URL>/p/:token/<filename>` (ideal for asset libraries, image packs, PDF bundles, or multi-file feeds without manually defining 50 slots).
    - `stable` — Named slots mapped atomically to live URLs (`/p/:token/:slot` or `/p/:token` for single-slot).
    - `versioned` — Immutable URL per committed generation (`/p/:token/<filename>`).
  - `include_filter` / `exclude_filter`: optional filename/media-type globs controlling which incoming files are exposed publicly (e.g., publish all images/PDFs while keeping internal `table.json` private).
  - `collision_policy` (for `directory` mode with multiple upstream edges): `error` (default — fails explicitly with `duplicate_filename`) \| `prefix_by_alias` (`<edge_alias>/<filename>`).
  - `slots[]` (for `stable` mode): `{ slot_name, source_filter, content_disposition: "auto" | "inline" | "attachment" }`
  - `passthrough_files`: optional glob of upstream metadata files (e.g., `table.json`) to forward unchanged alongside `manifest.json` on the output port without exposing them publicly.
  - `expires_at`, `max_downloads`, `rate_limit_per_min`
- **Capability Token Provisioning & Encryption:**
  - In `directory` and `stable` modes, the box auto-provisions a high-entropy 256-bit base64url capability token on first run (if none is active), storing `token_hash` (SHA-256) for constant-time hot-path HTTP lookups **and** `token_ciphertext` encrypted via the Secret Vault (`XChaCha20-Poly1305`) so every subsequent execution can decrypt its own active token to emit accurate absolute URLs in `manifest.json` — without ever storing plaintext tokens in SQLite or DB backups.
  - Operators can **Rotate Token** or **Revoke** at any time in the Inspector (`POST /api/boxes/:id/capabilities/rotate`).
  - URL base resolves from `AUTO_PUBLIC_URL` (falling back to `http://<listen-addr>` in local dev, clearly flagged `local URL` in the Inspector).
- **Output Port (`manifest`):**
  - On every successful commit, `publish_files` writes `manifest.json` into its generation (never exposed at `/p/:token` unless explicitly included) and pushes downstream like any other box:
    ```json
    {
      "mode": "directory",
      "base_url": "https://auto.example.com/p/k9x2...",
      "generation_seq": 14,
      "files": {
        "qx60-luxe.webp": {
          "url": "https://auto.example.com/p/k9x2.../qx60-luxe.webp",
          "media_type": "image/webp",
          "byte_size": 84120,
          "sha256": "8c4a...",
          "meta": { "width": 1600, "height": 900 }
        },
        "qx60-spec.pdf": {
          "url": "https://auto.example.com/p/k9x2.../qx60-spec.pdf",
          "media_type": "application/pdf",
          "byte_size": 412900,
          "sha256": "1f0e..."
        }
      }
    }
    ```
  - This guarantees that files exist as real immutable files in the flow while appearing as resolved `https://...` URLs in any downstream feed — and updating an asset in `Files & Table` reactively updates `Publish (Assets) → Transform → Publish (Feed)`.
- **Execution:**
  - Zero-copy reflink-clones selected pinned upstream files into its own generation directory (O(1) on APFS/Btrfs/XFS).
  - Atomically commits generation + updates `capabilities.slots_json` + updates `file_pins` in one SQLite transaction.
  - If an upstream box fails, `Publish` never runs and the live URLs continue serving the last committed generation uninterrupted.
- **Serving Security & Content-Type Policy (File-Type Agnostic):**
  - Hot-path `/p/:token` authorization hashes the request token with SHA-256 and looks up `capabilities.token_hash` (never decrypting on public reads). Revoked/expired tokens return generic `404 Not Found`.
  - Served cookie-free with `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `ETag: "<sha256>"`, `Accept-Ranges: bytes`, and `Content-Security-Policy: sandbox`.
  - Safe non-active media types (`image/png`, `image/jpeg`, `image/webp`, `image/avif`, `image/gif`, `video/*`, `audio/*`, `application/pdf`, `application/json`, `text/plain`) default to `Content-Disposition: inline` with conditional `If-None-Match` (`304 Not Modified`) and conservative `Cache-Control: public, max-age=60, stale-while-revalidate=300` (or `immutable` for `versioned` mode) so external feeds, browsers, and CDNs embed them cleanly.
  - Potentially active web content (`text/html`, `image/svg+xml`, `application/javascript`, `application/xhtml+xml`) always forces `Content-Disposition: attachment` unless explicitly opted in.

---

### 6.9 App 8: `timer` (Exact UTC Signal Source)

- **Schedule Math:**
  ```text
  tick(n) = anchor_utc_ms + offset_ms + n * interval_ms
  interval_ms >= 1000
  0 <= offset_ms < interval_ms
  ```
- **Execution:**
  - Dedicated `TimerScheduler` task sleeps using `tokio::time::Instant` (monotonic) for local intervals and reconciles against persisted UTC `next_due_ms` on wake, clock jumps, and startup.
  - Inserts `timer_ticks` with `UNIQUE(box_id, schedule_version, scheduled_at_ms)` + empty generation + `outbox` trigger rows in one transaction.
  - Misfire policies: `coalesce` (default — fires one tick with `missed_count`), `skip`, or `bounded_replay` (capped at `max_replay`).
  - Manual **Run** on a Timer executes **Trigger Now** without altering `next_due_ms`.
  - Node displays live ticking countdown (`next 04:12`) in monospace directly on the WebGL2 canvas.

---

## 7. Visual Design & Custom WebGL2 Spatial Engine

### 7.1 Aesthetic Language ("Precision Instrument")

The interface rejects rounded SaaS pastel cards and drop shadows in favor of an austere, high-craft technical instrument aesthetic:

- **Palette:**
  - Canvas Void: `#050608` (deep matte obsidian with subtle radial vignette)
  - Grid Hairlines: `#12151C` (minor) / `#1C212C` (major octave)
  - Node Surface: `#0B0D12` with `1px` crisp SDF border `#1F2430` (selected: `#E6ECF5`, hovered: `#3B4459`)
  - Typography: `#EDF1F7` primary, `#7C8599` secondary telemetry, `#454D5E` dim metadata
  - Semantic Emissive Accents (muted in idle, luminous only during motion/state):
    - **Active / Data Pulse:** Ice Cyan `#6EE7FF`
    - **AI Streaming:** Spectral Violet-White `#C4B5FD` → `#F5F3FF`
    - **Waiting Human (HITL Form):** Precision Amber `#FBBF24`
    - **Committed Success Flash:** Signal Emerald `#34D399` (decays over 600ms back to calm neutral)
    - **Failed:** Surgical Crimson `#FB7185`
- **Typography:**
  - Labels: `Inter` / system geometric sans (tight tracking, crisp weight contrast)
  - Telemetry / IDs / Timings / Schemas: `JetBrains Mono` / `SF Mono` (`tabular-nums` everywhere so live counters never jitter)
- **Motion:** Spring-damped camera (`stiffness: 260, damping: 28`), smooth exponential decay on pulses and success flashes, respects `prefers-reduced-motion` (disables bloom shimmer & ambient drift while keeping crisp static state indicators).

### 7.2 Custom WebGL2 Multi-Pass Render Pipeline (`GLSL 300 es`)

Zero React components inside the canvas. A single `<canvas>` runs a `requestAnimationFrame` loop driven by dirty-tracking (renders at 120fps during motion/animation/active pulses; drops to 0% GPU idle when static).

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Framebuffer A (Scene RGBA8, native DPR)                              │
│  Pass 0: Procedural Logarithmic Grid + Running-Node Ambient Field    │
│  Pass 1: Instanced GPU-Tessellated Cubic Bezier Edges + Live Wires   │
│  Pass 2: Instanced SDF Box Nodes (borders, bevel, progress, peer rim)│
│  Pass 3: High-DPI Dynamic Text Atlas + GPU Peer Precision Reticles   │
└───────────────────────────────┬──────────────────────────────────────┘
                                │
┌───────────────────────────────▼──────────────────────────────────────┐
│ Framebuffer B (Emissive RGBA16F, half-res)                           │
│  Pass 4a: Render emissive-only geometry (pulses, active beacons,     │
│           streaming edge shimmers, hovered ports, selected rims)     │
│  Pass 4b: 3-stage Dual Kawase Blur downsample + upsample             │
└───────────────────────────────┬──────────────────────────────────────┘
                                │
┌───────────────────────────────▼──────────────────────────────────────┐
│ Pass 5: Composite to Default Screen Buffer                           │
│  scene + bloom * intensity + subtle filmic tone curve + micro-grain  │
└──────────────────────────────────────────────────────────────────────┘
```

#### Shader Details

1. **Pass 0 — Infinite Procedural Logarithmic Grid (`grid.frag`):**
   - Fullscreen triangle; transforms `gl_FragCoord` via inverse view-projection matrix into world coordinates.
   - Computes two adjacent zoom octaves (`pow(4.0, floor(log(zoom)/log(4.0)))`) and smoothly cross-fades hairline crosshairs + micro-dots with `fwidth`-based antialiasing — zero aliasing or popping across 0.08x to 4.0x zoom.
   - Evaluates up to 16 active running-node positions passed via uniform buffer to cast a faint, artistic radial field glow onto the surrounding grid intersections.

2. **Pass 1 — Instanced Cubic Bezier Edges + Light Pulses (`edge.vert` / `edge.frag`):**
   - One instanced triangle strip mesh of `S = 48` segments along `t ∈ [0, 1]` shared across all edges.
   - Per-instance attributes: `vec2 p0, p1, p2, p3`, `uint flags` (`data` vs `trigger`, `selected`, `streaming`), `float pulse_t` (head position `0..1`, or `-1` inactive), `float pulse_intensity`, `vec3 accent_color`.
   - Vertex shader evaluates exact cubic Bezier position `B(t)` and tangent `B'(t)` to expand normal ribbon width in screen-space pixels (constant visual stroke thickness across zoom levels).
   - Fragment shader computes exact signed distance from ribbon centerline with `fwidth` antialiasing, dashed pattern for `trigger` edges, directional shimmer for `streaming` AI edges, and a sharp comet-tail light pulse (`exp(-abs(t - pulse_t) * tail)`) that writes bright HDR values into the emissive buffer.

3. **Pass 2 — Single-Draw-Call Instanced SDF Box Nodes (`node.vert` / `node.frag`):**
   - All visible boxes render in **one `drawElementsInstanced` call**.
   - Per-instance attributes (tightly packed `Float32Array` / `Uint32Array`, exact **48 bytes/node**, 16-byte aligned):
     - `vec4 rect` (16 B): `x, y, w, h`
     - `u32 state_flags` (4 B): bits `[0..3]` state enum (0..7), `[4..7]` app_kind (0..7), `[8]` selected, `[9]` hovered, `[10]` hitl_pending, `[11]` cache_hit, `[12]` disabled, `[13]` has_draft_assets
     - `f32 progress` (4 B): `0.0..1.0` or negative for indeterminate perimeter scanline
     - `f32 flash_age` (4 B): seconds since last commit/error for smooth decay flash
     - `u32 port_counts` (4 B): low 16 bits = in_ports, high 16 bits = out_ports
     - `u32 peer_flags` (4 B): bitmask / color index of remote peer currently selecting or dragging this box
     - `u32 telemetry_meta` + `vec2 reserved` (12 B): gen_seq / file_count / padding for 16-byte GPU stride alignment
   - Fragment shader evaluates rounded-box SDF `sdRoundedBox(p, size, radius)`:
     - Crisp 1px screen-space border via `fwidth(d)`
     - Subtle 1px top-edge specular highlight (`smoothstep` on `uv.y`) giving physical hardware-module depth
     - Running state: animated luminous perimeter scanline / arc tracing the box border using perimeter arc-length parameterization
     - Port sockets rendered via circular SDFs on left/right edges with magnetic hover highlight
     - Semantic LOD: below `zoom < 0.35`, smoothly simplifies internal detail into a high-contrast architectural telemetry block.

4. **Pass 3 — High-DPI Dynamic Text Atlas + Peer Precision Reticles (`text_atlas.ts`, `reticle.frag`):**
   - Renders native crisp typography (`Inter` + `JetBrains Mono`) into an offscreen `Canvas2D` shelf-packed `2048×2048` RGBA texture at `window.devicePixelRatio`, cached per `(string, font, size, color)` with automatic LRU eviction.
   - Each box emits 3–4 instanced quads: App Tag (`AI SEARCH`), Box Name (`Market Intel`), Status/Telemetry Line (`gen #14 · 3 files · 1.2s` or `streaming · 412 tok`).
   - Vertex shader snaps quad origins to physical device pixels (`floor(screen_pos)`) so text is indistinguishable from native macOS CoreText while staying 100% GPU-instanced at 120fps.
   - **Multiplayer Peer Reticles (infra-styled, zero DOM lag):** Each remote operator connected to the project renders directly on GPU as a crisp `9px` SDF crosshair/reticle with a subtle deterministic muted accent color (cyan, mint, amber, lavender) and a tiny pixel-snapped monospace handle (`tom`, `alex`) drawn from the text atlas. Positions interpolate smoothly via critically damped lerp from 30Hz binary cursor frames to 120fps. When a peer selects a box, drags a box, or drags a live connection wire, peers see a `1px` tinted SDF outline and live Bezier wire preview in real time.

### 7.3 Spatial Index & Canvas Interactions

- **Spatial Hash Grid / Flat R-Tree (`spatial.ts`):** Rebuilt incrementally on node move; O(1) hover/click hit-testing for boxes, ports, and Bezier edge proximity.
- **Interactions:**
  - Drag box (multi-select aware) with 8px subtle magnetic alignment guides against neighbor edges/centers; streams ephemeral drag positions over WebSocket at 30Hz and commits final coordinates once on drop.
  - Drag from output port → live glowing preview Bezier curve snaps magnetically to compatible input ports (highlights incompatible port types in crimson with inline tooltip reason; prevents cycle creation before drop; visible live to connected peers).
  - Double-click box → open Inspector; click inline Run glyph or press `R` on selected box → immediate Run (or Quick Form modal for `input_form`).
  - `Space + Drag` / two-finger trackpad pan; pinch / scroll zoom anchored strictly under pointer.
  - Per-operator local Undo/Redo stack (`Cmd+Z` / `Cmd+Shift+Z`) storing inverse `GRAPH_CMD`s for the operator's own graph/config edits — verified against current entity revisions so undoing never silently reverts a teammate's concurrent changes.
  - Keyboard-only navigation mode + `Cmd+K` palette for complete accessibility and speed.

### 7.4 Bidirectional Binary WebSocket Protocol (Telemetry + Multiplayer + Commands)

Endpoint: `GET /ws/projects/:id` (single multiplexed WebSocket per active canvas tab, little-endian binary frames).

Instead of complex CRDTs (which can merge concurrent edge creations into invalid DAG cycles), the server runs **two distinct lanes** over the same socket:
1. **Ephemeral Presence Lane (RAM-only broadcast, ~5 µs fan-out, never touches SQLite):** Cursors, peer selections, live drag previews, and live port-wiring previews.
2. **Server-Authoritative Command Lane (group-committed to SQLite → delta broadcast to all peers):** Box/edge CRUD, config edits, position commits, and execution commands (`run`, `cancel`, `retry`, `submit`), using **per-entity optimistic concurrency** (`expected_config_rev` on the edited box rather than a coarse project lock) so Operator A editing Box 1 and Operator B dragging Box 2 or running Box 3 never conflict.

**Dense GPU Slot Mapping (`box_slot`, `edge_slot`):** Each project's in-memory `ProjectRoom` assigns compact dense `u32` slot indices (`0..N-1`) to active boxes and edges, returned in `GET /api/projects/:id/graph` and in every `GRAPH_DELTA` (`add_box` / `add_edge`). This lets the WebGL2 decoder index directly into `Float32Array` instance buffers in O(1) with zero per-frame hash lookups.

Large binary file uploads (`asset_table`, `input_form`) stay on multipart HTTP streaming endpoints so multi-megabyte files stream directly to NVMe without stalling low-latency WebSocket frames.

Every frame begins with a 4-byte header: `[u8 msg_type, u8 flags, u16 count_or_len]` (`count` for fixed-stride array frames `0x01`/`0x02`/`0x10`/`0x11`/`0x12`; `0` for variable-length frames carrying an explicit `u32 json_len` so payloads > 64 KB are supported seamlessly).

#### Server → Client Frames

| `msg_type` | Name | Payload Layout | Browser Target |
|---|---|---|---|
| `0x01` | `NODE_STATE_BATCH` | `count × 28 bytes`: `[u32 box_slot, u8 state, u8 app_flags, u16 rsvd, f32 progress, u32 gen_seq, u32 file_count, u32 last_duration_us, u32 cost_microusd]` | Written **directly** into WebGL instance buffer (`gl.bufferSubData`); zero React state updates |
| `0x02` | `EDGE_PULSE` | `count × 12 bytes`: `[u32 edge_slot, u8 kind, u8 rsvd[3], f32 intensity]` | Appends to WebGL `PulseRing` immediately |
| `0x03` | `STREAM_CHUNK` | `[u32 box_slot, u8 stream_kind, u8 rsvd, u16 utf8_len, u8[utf8_len]]` | Sent only to peers focused on `box_slot` (replays last 64 KB ring buffer immediately on focus!) |
| `0x04` | `HOST_TELEMETRY` | `24 bytes`: `[u32 dispatch_p95_us, u16 active_workers, u16 queue_depth, u32 wal_kb, u32 rss_mb, u64 bytes_per_sec]` | Throttled 2 Hz update to floating `TopBar` |
| `0x05` | `GRAPH_DELTA` | `[u64 graph_rev, u32 actor_peer_id, u32 json_len, utf8 delta_json]` | Authoritative graph mutation (including assigned `box_slot`/`edge_slot`) applied immediately across all peers |
| `0x10` | `PEER_ROSTER` | `[count × { u16 peer_id, u8 color_idx, u8 handle_len, utf8 handle }]` | Updates WebGL peer reticle registry + quiet `TopBar` peer pill |
| `0x11` | `PEER_CURSORS` | `count × 12 bytes`: `[u16 peer_id, u8 tool_state, u8 rsvd, f32 world_x, f32 world_y]` | Written directly into WebGL peer interpolation buffer (zero React re-renders) |
| `0x12` | `PEER_ACTION_PREVIEW` | `[u16 peer_id, u8 kind (select \| drag_boxes \| wire_preview), u8 count, payload...]` | Renders peer 1px selection rims, live box drags, or live wire Beziers on GPU |
| `0x1F` | `CMD_ACK` | `[u32 client_req_id, u8 status (0=ok, 1=conflict, 2=cycle, 3=err), u16 err_len, utf8 detail]` | Resolves sender's pending optimistic command or snaps back on conflict |

#### Client → Server Frames

| `msg_type` | Name | Payload Layout | Server Behavior |
|---|---|---|---|
| `0x80` | `HELLO` | `[u64 last_graph_rev, u64 last_event_seq]` | Registers peer in project room; server replies with `PEER_ROSTER` + full `NODE_STATE_BATCH` snapshot + any missed `GRAPH_DELTA` |
| `0x81` | `CURSOR_MOVE` | `10 bytes`: `[u8 tool_state, u8 rsvd, f32 world_x, f32 world_y]` (rate-capped 30Hz) | RAM-only fan-out via `PEER_CURSORS` |
| `0x82` | `ACTION_PREVIEW` | `[u8 kind (select \| drag_boxes \| wire_preview), u8 count, payload...]` | RAM-only fan-out via `PEER_ACTION_PREVIEW` |
| `0x83` | `GRAPH_CMD` | `[u32 client_req_id, u32 json_len, utf8 cmd_json]` (`add_box`, `rename_box`, `move_boxes`, `toggle_box`, `update_config`, `delete_box`, `add_edge`, `update_edge`, `delete_edge`, `run_box`, `cancel_exec`, `retry_exec`, `submit_hitl`) | Validates DAG/`expected_config_rev` → group-commits to SQLite → sends `CMD_ACK` to sender + broadcasts `GRAPH_DELTA` / `NODE_STATE_BATCH` to room |
| `0x84` | `FOCUS_BOX` | `[u32 box_slot]` (`0xFFFFFFFF` = unfocused) | Subscribes peer to `STREAM_CHUNK` for `box_slot` and immediately replays the active attempt's in-memory 64 KB stream ring buffer so mid-run inspection shows prior queries/tokens |

### 7.5 Minimal Floating HUD (React 19)

- **Top Telemetry Bar (floating pill, top-left & top-right):** Project switcher, durability badge (`STRICT` / `BALANCED`), live engine metrics (`0.3ms dispatch · 2/8 workers · WAL 0.8MB`), quiet peer presence pill (`2 peers · tom, alex` — hidden when solo), connection dot, `Cmd+K` trigger.
- **`Cmd+K` Command Palette:** Fuzzy search to add any of the 8 apps, jump to or run any box, create a project from one of **3 embedded starter templates** (*Asset Library + Offer Feed*, *AI Research & HITL Brief*, *Sub-ms Scheduled Pipeline*), open Secret Vault, export `.auto.toml`, switch projects, or open Engine Diagnostics.
- **Right Floating Inspector Drawer (mounts only when a box is selected, dismissible with `Esc`):**
  - **Configure:** Schema-driven minimal form (plus dedicated `Files & Table` drag-and-drop asset library + lookup table editor for `asset_table`), template variable autocomplete (`{{inputs...}}`), secret picker, fan-in policy (`FIFO` / `Coalesce`), quick Run & Cancel buttons.
  - **Stream (live):** Real-time AI search queries, sources discovered, token stream, or HTTP download progress.
  - **Files:** Virtualized file-type agnostic list of current generation files (or selected historical generation) with rich inline previews where applicable (high-res image viewer + zoom/dimensions, syntax-highlighted JSON tree, rendered Markdown with clickable citations, CSV/JSONL table, PDF/audio/video inline preview, hex/metadata fallback for any arbitrary binary file), download button, and SHA-256 copy.
  - **History:** Paginated execution log showing operator attribution, exact pinned upstream generations, duration in µs/ms, token/cost breakdown, error diagnostics, and one-click **Retry Exact Inputs**.
- **Standalone Public Form (`/f/:token`):** Minimal centered obsidian instrument card with zero navigation chrome, fast drag-and-drop file upload (any file type), instant submission confirmation + optional execution status feedback.

---

## 8. CLI, Declarative Graphs & Infra Ergonomics

The `auto` binary acts as both server daemon and first-class operator CLI:

```bash
# Start server + embedded WebGL2 UI (auto-opens or binds --listen)
auto serve --listen 127.0.0.1:4200 --public-url https://auto.example.com --data-dir ./.auto-data

# Manage operator accounts (infra-style, no SaaS orgs/invites)
auto user add alex
auto user list
auto user disable alex

# Manage encrypted secrets
auto secret set OPENAI_API_KEY
auto secret set XAI_API_KEY --project market-intel
auto secret list

# Trigger any box from terminal & stream live AI/execution output
auto run market-intel topic-form --input topic="photonic interconnects" --watch
auto run market-intel ai-search --watch

# Live event stream (structured or pretty monospace)
auto tail market-intel --json

# Git-friendly declarative project export / import (or bundled archive with asset_table files)
auto export market-intel > market-intel.auto.toml
auto export infiniti-feed --bundle infiniti-feed.auto.tar.zst
auto import market-intel.auto.toml
auto import infiniti-feed.auto.tar.zst

# Archive aged SQLite events to compressed immutable zstd segments (keeps hot DB lean)
auto events archive --older-than 90d --out /var/lib/auto/archives/

# Consistent online backup & safe restored-paused restore
auto backup /mnt/backup/auto-2026-12-16
auto restore /mnt/backup/auto-2026-12-16 /var/lib/auto-restored
auto resume --data-dir /var/lib/auto-restored

# Built-in bare-metal performance verification suite
auto bench --all
```

### Configuration Precedence & Environment Variables

Precedence: **CLI flags > Environment variables > `<data-dir>/config.toml` > Built-in defaults**.

| Env Var | CLI Flag | Default | Purpose |
|---|---|---|---|
| `AUTO_LISTEN` | `--listen` | `127.0.0.1:4200` | HTTP/WS bind address |
| `AUTO_PUBLIC_URL` | `--public-url` | `http://<listen>` | Public origin used in `/p/:token` `manifest.json` & `/f/:token` links |
| `AUTO_DATA_DIR` | `--data-dir` | `./.auto-data` | SQLite, immutable store, drafts, backups root |
| `AUTO_MASTER_KEY` | `--master-key-file` | `<data-dir>/master.key` | 32-byte XChaCha20-Poly1305 vault key |
| `AUTO_DURABILITY` | `--durability` | `strict` | `strict` (`FULL` + dir fsync) or `balanced` (`NORMAL` WAL) |
| `AUTO_HTTP_ALLOWLIST` | `--http-allowlist` | *(empty)* | Comma-separated CIDRs/hosts exempt from SSRF guard (e.g. local Ollama `127.0.0.1:11434`) |
| `AUTO_MAX_UPLOAD_BYTES` | `--max-upload-bytes` | `268435456` (256 MB) | Streaming multipart upload cap per file |
| `AUTO_ADMIN_USER` / `AUTO_ADMIN_PASSWORD` | — | *(interactive first boot)* | Non-interactive initial operator bootstrap |
| `AUTO_NO_AUTH_LOCAL` | `--no-auth-local` | `false` | Local-only `127.0.0.1` dev convenience bypass |

### Declarative `.auto.toml` Format

Every project serializes cleanly to a readable TOML file (secrets referenced strictly by name, never plaintext):

```toml
[project]
name = "Market Intel"
slug = "market-intel"
retention_days = 14

[[boxes]]
id = "topic-form"
app = "input_form"
pos = [120, 260]
[boxes.config]
title = "Research Topic"
fields = [{ name = "topic", label = "Topic", type = "text", required = true }]

[[boxes]]
id = "web-research"
app = "ai_search"
pos = [440, 260]
[boxes.config]
provider = "xai"
model = "grok-4"
api_key_secret = "XAI_API_KEY"
query_template = "Latest technical breakthroughs and key players in {{inputs.in.topic}}"
cache_ttl_seconds = 3600

[[edges]]
from = "topic-form:out"
to = "web-research:in"
kind = "data"
```

---

## 9. Security, Secret Vault & Authentication

- **Authentication (Local-First Multi-Operator Infra Model):**
  - First run initializes an operator account (via interactive CLI setup, `AUTO_ADMIN_PASSWORD`, or first-boot local setup screen). Additional trusted team operators are added cleanly via `auto user add <username>` (or a minimal operator drawer) — no orgs, email invites, or SaaS RBAC spreadsheets.
  - All authenticated operators collaborate freely on flows in real time, with every graph edit and execution attributed to `actor_user_id` in `events` and displayed via their handle on GPU peer reticles.
  - Passwords hashed with **Argon2id**. Browser sessions use `HttpOnly; SameSite=Lax; Secure` cookies storing only SHA-256 hashes in `sessions`. Strict `Origin`/`Sec-Fetch-Site` checks on state-changing requests.
  - Programmatic & CLI access uses revocable scoped Bearer API tokens (`auto_tok_...`, SHA-256 hashed at rest).
  - Optional `--no-auth-local` flag strictly bound to `127.0.0.1` for single-user desktop development.
- **Secret Vault (`crates/core/src/vault.rs`):**
  - Encrypted at rest using **XChaCha20-Poly1305** with a 256-bit master key loaded from `AUTO_MASTER_KEY` env var or `<data-dir>/master.key` (`0600`).
  - Plaintext values are never returned by config or secret-list APIs; every resolved secret is registered into the attempt's `Redactor` so accidental inclusion in error messages, HTTP traces, or audit events is replaced with `[REDACTED:<secret_name>]`.
  - Supports `key_version` for offline master-key rotation (`auto secret rotate-key`).
- **SSRF, Path & Public Isolation:**
  - IP-pinned HTTP connector prevents DNS rebinding and blocks loopback/private/link-local/metadata CIDRs by default; explicit `AUTO_HTTP_ALLOWLIST` allows local inference servers (`127.0.0.1:11434`, etc.).
  - Public capability URLs (`/p/:token`, `/f/:token`) enforce per-token rate limits, upload byte caps, strict CSP/nosniff headers, and zero session cookie reliance.

---

## 10. Operations, Crash Recovery, Backup & Observability

### Startup Recovery Sequence
1. Run pending SQLite migrations safely.
2. Verify master key and store root accessibility.
3. Mark all `attempts` from prior `boot_id`s with `state = 'running'` as `lost`; apply each app's retry policy (retryable → re-queue; uncertain mutating HTTP → mark `failed` with `outcome_uncertain` for explicit operator review).
4. Scan `staging/`, `drafts/`, and `store/`: verify manifests and remove unreferenced orphan directories (plus `drafts/` belonging to tombstoned boxes); verify referenced committed generations exist.
5. Check `system_state.restored_paused`: if set, keep timers, outbox dispatch, and public capability routes suspended until `auto resume` clears the flag; otherwise resume pending `outbox` deliveries and reconcile `timer_schedules` against current UTC time applying configured misfire policies.
6. Start background pin-safe GC and WAL passive/truncate checkpoint monitor.
7. Expose `/api/health/ready` = `200 OK`.

### Graceful Shutdown
1. Stop admitting new HTTP runs and timer ticks.
2. Cancel or wait up to `--shutdown-grace` (default 10s) for active attempts to commit cleanly.
3. Flush the Group-Commit SQLite Writer queue and run a `WAL` checkpoint.
4. Exit cleanly with zero orphan threads/handles.

### Consistent Online Backup & Restored-Paused Safety
1. Acquire a short GC barrier in SQLite.
2. Take a consistent database snapshot using SQLite's online backup API (`rusqlite::backup::Backup`).
3. Enumerate every committed `generation_id` referenced in the snapshot and insert temporary `file_pins(holder_kind = 'backup')`, then release the GC barrier (normal execution continues uninterrupted!).
4. Copy immutable generation files into `<backup-dest>/store/` (using hardlinks/reflinks when on same volume or streamed copy with SHA-256 verification to external/remote mount), write `backup_manifest.json` with SHA-256 checksums (excluding `master.key`, which operators back up separately).
5. Release backup `file_pins`.
6. **Restore (`auto restore`):** Verifies every checksum, reconciles in-progress attempts as interrupted, and boots in **`restored_paused` mode** (timers, outbox dispatch, and public capability URLs disabled) until the operator inspects state and runs `auto resume` — preventing duplicate external HTTP/AI side effects from stale backups.

### Production Deployment (Single-Machine Linux)
- Install static binary to `/usr/local/bin/auto`; run under an unprivileged `auto` service account via `systemd` (`Restart=on-failure`, `RestartSec=2s`, `LimitNOFILE=65536`, `ReadWritePaths=/var/lib/auto`, `ProtectSystem=strict`, `NoNewPrivileges=true`).
- Front with a minimal TLS reverse proxy (Caddy or Nginx) configured for WebSocket pass-through on `/ws/*`, streaming uploads (`client_max_body_size` matching `AUTO_MAX_UPLOAD_BYTES`), and `X-Forwarded-Proto`. No app server, Redis, or separate frontend host is needed.
- Hot operational events stay indexed in SQLite `events`; operators can periodically archive aged rows with `auto events archive --older-than 90d` (writes checksummed `.jsonl.zst` segments before pruning hot rows) without ever silently deleting history.

### Observability
- `GET /api/health/live` (process alive) and `GET /api/health/ready` (DB writable + disk headroom above watermark).
- `GET /metrics` (Prometheus text format): dispatch latency histogram, group-commit batch size & fsync latency, active workers by resource class, queue depths, WAL size, RSS, disk headroom, AI token & USD spend counters, cache hit ratio.
- Built-in Engine Diagnostics modal in UI (`Cmd+K → Diagnostics`) displaying live sparklines and host metrics.

---

## 11. HTTP & WebSocket API Contract

| Method & Route | Purpose |
|---|---|
| `POST /api/auth/login`, `POST /api/auth/logout`, `GET /api/auth/me` | Session auth |
| `GET/POST /api/projects`, `GET/PATCH/DELETE /api/projects/:id` | Project lifecycle |
| `GET /api/projects/:id/graph` | Full graph snapshot + `graph_rev` + dense `box_slot`/`edge_slot` IDs + current box states |
| `PATCH /api/projects/:id/graph` | Atomic graph/box/edge mutations with per-entity or `expected_graph_rev` checks (409 on conflict) |
| `GET /api/projects/:id/export`, `POST /api/projects/import` | Declarative `.auto.toml` (or `?bundle=true` `.auto.tar.zst` with `asset_table` files) export/import |
| `POST /api/boxes/:id/runs` | Accept manual run (`Idempotency-Key`, `expected_config_rev`, optional `form_payload` or multipart files) → `202` |
| `POST /api/boxes/:id/assets`, `DELETE /api/boxes/:id/assets/:name` | Multipart streaming file stage/removal for `asset_table` (`?commit=true` optional for atomic single-shot commit) |
| `POST /api/boxes/:id/preview` | Low-priority non-destructive `jaq` preview |
| `POST /api/executions/:id/cancel` | Durable cancellation + attempt fencing |
| `POST /api/executions/:id/retry` | Retry retained exact inputs |
| `POST /api/executions/:id/submit` | Submit human-in-the-loop `waiting_human` Input Form |
| `GET /api/boxes/:id/generations` | Paginated generation history + provenance + AI telemetry |
| `GET /api/generations/:id/files` | List files in a generation |
| `GET /api/files/:id/content` | Authorized streaming file content (`Range` + `ETag` supported) |
| `GET /api/projects/:id/events` | Cursor-paginated event history (with operator attribution) |
| `GET/POST/DELETE /api/secrets` | Vault secret management (write-only values) |
| `GET/POST/DELETE /api/boxes/:id/capabilities`, `POST .../rotate` | Inspect, create, rotate, or revoke `/p/:token` and `/f/:token` capability links |
| `GET /ws/projects/:id` | Bidirectional binary WebSocket (live telemetry, AI streams, peer cursors/previews, authoritative graph commands) |
| `GET /p/:token`, `GET /p/:token/:slot_or_file` | Public capability file download / directory asset serving (cookie-free, `ETag`, `Range`) |
| `GET /f/:token`, `POST /f/:token/submit` | Public capability standalone Input Form (supports multipart file uploads) |
| `GET /api/health/live`, `GET /api/health/ready`, `GET /metrics` | Health & Prometheus metrics |

---

## 12. Verification, Crash-Injection & Built-in Benchmark Suite

### Semantic Test Suite (`cargo test`)
- Running a box clears `current_generation_id` only when execution starts; `last_success_generation_id` stays intact.
- Failed/cancelled runs emit zero downstream outbox rows.
- Empty successful generation propagates and triggers downstream `min_files` validation cleanly.
- Running a middle box never triggers upstream predecessors; upstream reruns never mutate in-flight pinned inputs.
- Fan-out sibling isolation; fan-in `fifo` mixed-age semantics vs `coalesce` superseding semantics.
- Duplicate `Idempotency-Key` and duplicate `outbox` delivery produce strictly one logical execution.
- Cancellation and stale fencing tokens reject late worker commits.
- DAG cycle rejection across mixed `data` + `trigger` edges.
- `input_form` source mode + `/f/:token` arbitrary file uploads + HITL `waiting_human` pause/submit/reject flow.
- `asset_table` arbitrary file draft-staging (`asset_drafts` emits 0 downstream runs while staging) + atomic batch commit with zero-copy reflink preservation of unchanged files + `table.json` generation commit + `.auto.tar.zst` bundle round-trip.
- `ai_search` & `ai_prompt` streaming chunks vs atomic commit, mid-run `FOCUS_BOX` 64 KB ring replay, multimodal file attachments, JSON Schema validation failure (no partial commit), and TTL cache hit zero-copy clone.
- `transform_data` `per_file` / edge-aliased `collection` multi-input join / `jsonl_stream` + `raw_text` CSV/XML generation + cooperative timeout abort.
- `publish_files` zero-copy reflink clone, `directory` + `stable` + `versioned` modes, vault-encrypted token auto-provisioning & rotation, composable `manifest.json` output port with resolved public URLs, collision policy, passthrough metadata files, preserved last-good target on upstream failure, instant revocation.
- `timer` UTC offset math, unique tick deduplication, and `coalesce` / `skip` / `bounded_replay` misfires.
- Multiplayer WebSocket: concurrent edits to different boxes succeed without conflict; simultaneous conflicting config edits to the same box return `CMD_ACK(conflict)`; concurrent edge creations forming a cycle reject the second edge cleanly; ephemeral cursor/drag/wire frames broadcast at sub-millisecond RAM latency without touching SQLite.

### Crash-Injection & Security Matrix
- Fault injection points after: staging write, manifest sync, directory rename, SQLite group commit, and outbox delivery — assert zero lost acknowledged triggers, zero partial files visible, and full orphan cleanup on restart.
- Security suite: SSRF loopback/private/redirect/DNS-rebinding rejection, path-traversal filename injection, gzip-bomb abort, secret redaction in events/errors, capability token revocation, and active-content `attachment` enforcement.

### Built-in Benchmark Harness (`auto bench`)
Ships inside the binary so bare-metal performance can be verified on any target host:
1. `chain-100`: 100-box sequential propagation latency (p50/p95/p99 per hop).
2. `fanout-100`: 1 → 100 fan-out group-commit throughput & writer batch efficiency.
3. `jaq-matrix`: 10 KB, 1 MB, and 100k-line JSONL streaming transforms.
4. `reflink-publish`: 1 GB file zero-copy publish timing & RSS delta.
5. `stream-http`: 1 GB local HTTP fetch → disk with on-the-fly SHA-256 RSS & throughput.
6. `webgl-stress` (Playwright/browser harness): 2,000 boxes, 4,000 edges, 200 concurrent pulses at 120fps target.

---

## 13. Complete v1 Build Sequence & Acceptance Scenarios

Every milestone produces a working vertical slice culminating in the complete shippable `auto` binary:

1. **Workspace & Core Engine (`crates/core`):** SQLite schema + migrations, dedicated Group-Commit Writer, read pool, `fs_store` (staging, single-pass SHA-256, platform reflink clone, atomic rename, pin-safe GC), XChaCha20-Poly1305 Vault, DAG validator, per-box supervised actors, transactional outbox, fencing, timer scheduler, crash recovery, backup/restore, and `.auto.toml` codec.
2. **All 8 Built-in Apps (`crates/apps`):** `BoxApp` trait + template engine + streaming channel + `input_form` (source + HITL, arbitrary file uploads), `asset_table` (file-type agnostic library + lookup table with zero-copy unchanged-file reflinks), `ai_search` (pluggable providers + live search/token stream + multi-file generation + TTL cache), `ai_prompt` (multimodal + local OpenAI-compatible), `fetch_data` (SSRF IP-pinning + pagination), `transform_data` (native `jaq` + preview), `publish_files` (zero-copy `directory`/`stable`/`versioned` + composable `manifest.json` output port), and `timer`.
3. **Server, Bidirectional Binary WS Hub & CLI (`crates/server`):** Axum REST API + multipart streaming uploads, Argon2id session + API token auth, bidirectional binary WebSocket hub (live telemetry, ephemeral peer cursors/selections/drag/wire previews, server-authoritative per-entity graph commands), `/p/:token` & `/f/:token` public capability endpoints, full `clap` CLI (`serve`, `user`, `run`, `tail`, `secret`, `export`, `import`, `backup`, `restore`, `bench`), and `rust-embed` static bundling.
4. **Custom WebGL2 Spatial Engine (`web/src/engine`):** Multi-pass GLSL 300 es shaders (procedural logarithmic grid + active energy field, instanced cubic Bezier edges + comet pulses + live peer wires, single-draw-call SDF nodes + perimeter progress arcs + peer selection rims, high-DPI dynamic text atlas + GPU peer precision reticles, 3-stage dual Kawase bloom), spring camera + semantic LOD, spatial index, magnetic port wiring, undo/redo, and zero-React binary WS buffer pipeline.
5. **Thin Floating HUD & Public Form (`web/src/hud`, `web/src/public_form`):** Monochrome floating telemetry bar + quiet peer pill, `Cmd+K` command palette, Inspector (`Configure` / `Stream` / `Files` / `History`), `Files & Table` drag-and-drop asset library + lookup table editor, file-type agnostic inline viewers (image, JSON, Markdown, CSV, PDF, audio, video, binary hex), Quick-Run & HITL Form modals, collapsible activity tail, Secret Vault modal, Engine Diagnostics panel, built-in example flows, and standalone `/f/:token` page.
6. **Hardening & Benchmarks:** Full semantic test suite, multiplayer concurrency tests, crash-injection tests, security tests, `auto bench` verification, and release single-binary build.

### End-to-End Acceptance Scenarios

1. **AI Scraper + File Lookup Table → Live Offer Feed with Resolved Asset URLs (Multiplayer):**
   - Two operators (`tom` and `alex`) open the same project simultaneously; each sees the other's GPU-rendered crosshair reticle and live drags/wire previews at 120fps.
   - `tom` creates a `Files & Table` box (`Infiniti Assets`), drags in `qx60.webp`, `qx80.webp`, and `qx60-brochure.pdf`, and maps `model → hero_image / brochure` in the lookup table. Saving commits an immutable generation (`table.json` + files) and wires into `Publish Files` (`mode: directory`, exposing images & PDFs at `/p/:token/<filename>` while passing `table.json` + `manifest.json` downstream).
   - Meanwhile `alex` wires `Timer` → `AI Search` (`Infiniti Offers Scraper`, extracting structured current offers into `result.json`) and connects both `Publish Files (Assets):manifest` and `AI Search:out` into `Transform Data (jaq)` → `Publish Files (Offer Feed)`.
   - `Transform` joins `offers.json` + `table.json` + `manifest.json` in < 1 ms to emit `offer-feed.json` where every vehicle offer embeds full `https://.../p/<token>/qx60.webp` and `brochure_url` links — while the original files remain real immutable files in the flow.
   - Later, `tom` replaces `qx80.webp` in `Files & Table`: unchanged files reflink-clone in microseconds, `Publish (Assets)` atomically updates its directory and emits a fresh `manifest.json`, and `Transform → Publish (Offer Feed)` reactively refreshes without re-running the AI scraper.
2. **AI Research & Human-in-the-Loop Publishing Flow:**
   - User opens a public `/f/:token` form on their phone and submits `topic: "Silicon photonics 2026"` with an attached PDF brief.
   - Canvas immediately fires a cyan pulse from `Input Form` → `AI Search`.
   - `AI Search` perimeter shimmers violet-white; Inspector streams live search queries, URLs read, and synthesis tokens, then atomically commits `result.json`, `synthesis.md`, and `sources.json`.
   - Downstream `AI Prompt` transforms findings into an executive brief; downstream `Input Form` (HITL mode) lights up amber (`waiting_human`) showing the draft brief for operator edits.
   - Operator tweaks two sentences and hits `Cmd+Enter` → `Publish Files` zero-copy clones the approved report and atomically updates `/p/:token/brief.md`.
   - Operator later edits `AI Prompt`'s system instructions and hits Run: `AI Search` is untouched (zero re-search cost) and `AI Prompt` re-runs instantly against the pinned `AI Search` generation.
3. **High-Speed Scheduled Data Pipeline:**
   - `Timer` (every 15m + 2m offset) → `Fetch Data` (paginated JSON API) → `Transform Data` (native `jaq` in < 1 ms) → `Publish Files` (stable JSON slot).
   - Upstream API returns 503: `Fetch Data` retries with backoff, ultimately fails cleanly with empty current output; downstream never runs; live `/p/:token/data.json` keeps serving the last committed generation uninterrupted.
4. **CLI + Crash Recovery + Backup Drill:**
   - `auto export` writes clean `.auto.toml` to git; `auto run ... --watch` executes and streams output in terminal while connected browsers animate live pulses in sync.
   - `SIGKILL` mid-execution → restart reconciles lost attempt, fences stale work, resumes undelivered outbox, and boots in < 500 ms.
   - `auto backup` → `auto restore` boots in `restored_paused` mode, verifies every file SHA-256, and waits for explicit `auto resume`.
