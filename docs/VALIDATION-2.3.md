# AUTO 2.3 verification

**Development build · 16 December 2026 · Linux x86-64**

This archive includes source, a native Linux x64 Core executable, the compiled client, example data, a Git patch, checksums and test evidence. The owner process uses SQLite and local immutable file storage. Chrome tests used headless Chromium and software graphics. The CI workflow includes native targets for Apple silicon, Windows x64, Linux x64 and Linux arm64. Only the Linux x64 target was executed here. Signing, notarisation and release qualification remain open.

## Results

The release executable is 24,080,296 bytes. Its SHA-256 is `a431be95c8c990ece914b91d51f028306219a029b2c1d9126940d83377df956f`. The source handoff includes the Linux x64 Core executable. An additional temporary Linux Complete ZIP was built offline. The verifier opened the 2,782,997,918-byte archive, checked every member against the 46-entry checksum list and checked its AUTO executable against Core. Use the installer on the target machine to get the appropriate runtime.

- [74 passing Rust tests](results/rust.txt), including process interruption tests. The browser build passed TypeScript checks and Vite emitted a chunk size warning.
- [12 web unit tests, 7 packaging tests and release scenario results](results/verification.txt). The API, CLI, restore and four Chromium scenarios exercised the actual embedded release.
- [Model evidence](results/evaluation.json). The installed Qwen 3.5 4B answered the scoped tool question in 26.230 s cold and proposed the rename in 4.985 s warm in one release smoke test. A separate extraction run against the pinned worker achieved 12/14. The two errors concerned a signing amount and an offer assigned to the wrong vehicle. Retain human approval for money and contractual data.
- The environment denied Unix socket creation. The tests used AUTO’s authenticated loopback fallback. The launcher shells were checked locally. Native compilation or execution on Mac and Windows remains unverified.

### Performance samples

These results came from a shared Linux VM. The engine microbenchmarks used temporary storage. The 1 GB workload used the workspace volume. The large scene used Chromium SwiftShader software rendering. They do not establish physical hardware performance or any M2 Pro budgets.

| Measurement | Result | Method |
| --- | ---: | --- |
| Loopback admission | 5.04 ms p95 | 100 timed POST requests and 5 warmups. Includes HTTP client overhead. |
| Historical graph query | 1.60 ms p95 | Four tools, fixed cursor, 100 reads after 5 warmups |
| Chain successor notification | 4.08 ms p95 | 99 hops. This measures observable notifications. |
| Form to 100 successors | 285.08 ms | One fan-out sample. The hypothesis was under 120 ms. |
| Form through transform and publish | 58.39 ms p95 | 25 samples |
| Cached 10 kB and 1 MB filter | 0.316 and 32.871 ms median | 25 samples per size |
| 1 GB transfer | 189.3 MB/s | Loopback, digest and commit. Sampled RSS rose 8 MiB. |
| 1 GB publication | 3,312.57 ms | Clone or copy path, one sample. The fast publication hypothesis remains unproven. |
| Large WebGL2 scene | 5.01 fps, 283.3 ms p95 frame interval | 2,000 boxes, 4,000 edges, 200 pulses at 1280 × 800. No GL errors. The 120 Hz target needs a hardware GPU run. |

Raw results are in [loopback samples](results/latency.json), [native benchmarks](results/benchmarks.txt) and [the renderer sample](results/graphics.json). The SQLite microbenchmark includes historical configuration labels. The host uses strict writes.

## Reproduce the checks

Build the client and server as described in the README. The crash harness uses the test-only `auto-server/crash-tests` feature. Rebuild the release executable with default features before distribution. The following commands run against separately created temporary hosts. For the browser checks use Python with Playwright and a matching Chromium installation.

```sh
bin=target/release/auto
python3 -B scripts/test_package.py
python3 -B scripts/acceptance.py "$bin"
python3 -B scripts/rehearsal.py "$bin"
python3 -B scripts/check_assistant.py "$bin"
python3 -B web/tests/studio.py "$bin"
python3 -B web/tests/save_run.py "$bin"
python3 -B web/tests/collaboration.py "$bin"
python3 -B scripts/check_views.py "$bin"
python3 -B scripts/latency.py "$bin"
python3 -B web/tests/renderer.py "$bin"
"$bin" bench --chain-100 --fanout-100 --e2e --jaq-matrix --ws --sqlite
# Requires a temporary volume with several GiB of headroom
"$bin" bench --stream-http --reflink-publish
```

Set `AUTO_TEST_RUNTIME` to the pinned native worker archive to include the two platform packaging checks. For a Complete installation also run `python3 -B scripts/check_local.py /path/to/auto` and the separate [14-case model check](EVALUATION.md). Keep the latter's two known failures visible. Provider tests use fixtures or local test servers. No live OpenRouter, paid search or client credentials were used.

## Coverage of the supplied 26 acceptance scenarios

Each row states the scope exercised. A row with an open item requires further qualification. All rows share the platform limit above.

| ID | Evidence from this build | Still to verify or implement |
| --- | --- | --- |
| A01 | Fresh loopback boot, private sign-in ticket, CSRF, live CLI, headless restart and UI denial | Signed launch, packet-level network isolation and OS packaging on all targets |
| A02 | Stations and three Gauge readings. Mill Bridge stayed at 0.92 m while Convert failed, then changed to 0.96 m. A reference update left the slot unchanged. | Repeat on remaining targets |
| A03 | Historical file digest and failed snapshot survived later publication, backup and restart. | Eight-day retention soak and seeks over a million transactions |
| A04 | Forked at outage, edited a checkout, evaluated the original failure as null, merged and reverted. Original and current files held their digests. | Repeat on remaining targets |
| A05 | Competing edits, invalid graph rollback, three-way conflicts, stale apply and merge refusals | More complex criss-cross and concurrent asset histories |
| A06 | Config checks on dispatch and publication, activation versions, incomplete selections rejected | More interleavings of wiring changes, queued deliveries and revoked authority |
| A07 | Reference-first matching, shared-ancestor diamond, TTL, capacity, duplicates, late arrival, replacement and errors | Arbitrary key expressions need an upstream transform. Exhaustive multi-match ordering remains open. |
| A08 | Frozen retry retains later edits. Save & run checks the preview against head and inputs. Browser test repeats the stale request. | Exact reproduction across evaluator upgrades |
| A09 | Simultaneous opposing decisions yielded one winner, rejected stale input, invalid review payload and public review tests | Exhaustive reviewer principal, role and link combinations |
| A10 | Queued cancellation, durable event replay, presence, revocation, live edit and telemetry | Long client disconnections, automatic recovery and metrics under load |
| A11 | Abrupt termination at staging, synced manifest, rename, commit and delivery. Interrupted billable requests retain uncertainty. | Filesystem-specific power loss, pruning interruptions and repeated disk faults |
| A12 | Same-length corruption detected, orphan cleanup and damaged backup rejection | Complete read-path audit under concurrent corruption |
| A13 | Bounded matching, throttling, deduplication, origin and payload limits | Full combined saturation, disk exhaustion and fair-drain tests |
| A14 | Online backup, byte damage rejection, empty destination guard, paused across two restarts, stale resume plan rejected | Mixed load with payments, timer backlog and crash during resume |
| A15 | Bundle and checkout round trips, unchanged hash checks, scoped access revocation | Exhaustive combinations of nested views, large files and legacy migrations |
| A16 | Dropped a CSV, proposed a rule and a regional view, merged it, inspected and filtered the Regional Operations sample. Invalid primitive rejected. | General conversational synthesis, multi-source views and every role-default variant |
| A17 | Previous definition and six rows reproduced at an old cursor after a view edit. Relative day predicate, read-only responses and trend gaps checked. | Real three-month history crossing several edits in one session |
| A18 | 390 × 844 Chromium. Opened a row, asked why it was excluded, browsed history and approved through a deep link with no authoring canvas. | Physical phones, touch-target audit and notification delivery |
| A19 | Offline fixture selected IDs 1, 2 and 3. QX60 inspection kept 1. Browser tested draft and merge. | Wider spelling, locale and irregular file variants |
| A20 | Proposal conflicts, stale activation and checkout, same-key replay, conflicting payload | Extended multi-client stress during proposal refresh |
| A21 | Two isolated sessions with different operators. Camera share, follow, return, private thread, explicit sharing and revocation. | Reconnect after network partition and multiple simultaneous followers |
| A22 | A changed baseline refused approval. Direct republish without fresh approval blocked. | Forced interleaving after approval and before swap. Protected slots currently target one file per slot. |
| A23 | DST and interval misfires, next three occurrences, single exception and duplicate exception rejection | Sleep and wake on physical hardware and zone database upgrades |
| A24 | Model settings, local Qwen, policy checks and mock provider transports | Live model availability, billing, privacy controls, mid-stream switch at each provider |
| A25 | Malformed and incomplete outputs, schema and unknown operation failures, restricted typed proposals | Wider adversarial corpus and independent review before handling sensitive data |
| A26 | Durable ordering, graph cycle tests, timer replay and headless Linux operation | OS clock rollback during graph rewiring, remaining native targets and full performance matrix |

## Engineering boundaries

- **Data and migration.** This build preserves the upstream host layout, including `auto.sqlite3`, historical generation directories and millisecond timestamps. Generation files share bytes through content-addressed objects and hard links. Some input and draft material stays in the existing file layout. Use a local filesystem that supports hard links. Preserve the separate master key before first boot of any restore. A baseline import test covers existing projects. No rehearsal used a real customer database.
- **History.** Definitions and runtime records use a project transaction sequence. Some older endpoints expose current state only. Prefer explicit historical queries and the evidence routes in the history guide. Local evaluation focuses on transforms. No older evaluator binaries are archived. Matching uses field, trace or ancestor keys. An over-capacity automatic delivery records a resolution event.
- **Access and durability.** The CLI can use an owner socket or authenticated loopback. The Windows implementation uses loopback control. Keep the host and data directory private. Remote TLS requires a proxy. Some original editor routes coexist with v2 routes. Omitted idempotency headers retain compatibility on several operations. Some reply receipts use a separate reservation and completion, with an interrupted reservation left pending. The route index covers common shapes. Full client parity, strict enforcement across the legacy surface and independent security review remain open.
- **AI.** Core has local rule-based assistance. Complete uses a separately launched, authenticated llama.cpp process. The assistant supports specific typed edits, selected examples and scoped questions. Arbitrary application generation, unattended general extraction, comprehensive turn streaming, and an external search service working without configuration remain open. Model outputs can be wrong even when schema checks pass.
- **Experience.** The canvas uses WebGL2 and DOM controls. Views implement a bounded declarative vocabulary. Single-source projections are limited to 2 MiB inputs. Each landing view, gesture, layout comparison, lens composition and keyboard path still needs design and accessibility review. Phone tests used browser emulation.
- **Testing changes.** Clean launch starts empty. Crash tests ask for starter content explicitly and assert recovery of eligible local work within the same execution. Bundle tests enable imported projects explicitly. Retention tests preserve evidence. These changes align inherited expectations with the new lifecycle.
