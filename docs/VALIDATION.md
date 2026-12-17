# AUTO 2.5 verification

16 December 2026 · Local development preview · Linux x86-64

Build identity is in the archive’s SHA256SUMS. The supplied source is based on 1dd1cec7a90aee576eb2d480e42e2fc1f3d77f2a. The standard build embeds the editor in the executable and ships without model weights. The launchers also support native compilation.

## Results for this build

- **Rust** · 77 tests passed with crash injection enabled. The suite includes local HTTP and model simulations, structured proposal checks, matching, retry, history, publication, access and process interruption. See [test names](results/v25/rust.txt).
- **Web** · TypeScript compilation, the Vite build and 15 frontend tests passed. The four test files cover the clock, camera and engine, binary channel and timers.
- **Packaging** · Five Python checks passed. Two optional runtime archive checks were skipped. The pinned model payload is excluded. See [release checks](results/v25/checks.txt) for interactive tests on the embedded build.
- **Browser** · Python Playwright drove Chromium in a software-rendered Linux session. It used real temporary hosts, sample files and an isolated synthetic OpenRouter credential. The browser prepared a hosted question, inspected the data about to be sent and cancelled. No external AI inference or paid search was performed.
- **Recovery** · During testing a bookmark taken just before another transaction in the same millisecond could be rejected on reopening. Host-issued times now match the journal's millisecond resolution. A regression test covers the tie and an explicit microsecond timestamp between recorded changes. The backup rehearsal checks an isolated fix, merge, revert, corrupt copy, protected restart and resume.
- **Upgrade** · A separate test created two projects using the old 2.3 Linux executable, published a file and started the new version twice. It compared IDs, original file hashes, historical pointers and the disabled schedule and publisher. This test needs an independent 2.3 executable. User databases were left untouched.

## Loopback timing

The Linux executable is 24,994,248 bytes. A separate local run of **scripts/latency.py** recorded 100 samples after five warmups on the four-tool River project. From the Python HTTP client, admission took 1.81 ms at the median and 4.63 ms at p95. Fetching a historical graph took 1.21 ms at p95. These small-fixture measurements include loopback overhead. See the [raw samples](results/v25/latency.json). The million-event benchmark remains open.

## Where the build stops

Treat this as a local trial. macOS, Windows and arm64 installation, Safari, VoiceOver, physical trackpad behaviour, power-loss guarantees and real provider responses remain unverified. The default is loopback. The host account has access to local project files. Store the vault master key separately from backups. The sandbox used the authenticated loopback control fallback.

**Assistant.** The host constructs project and selection context and accepts bounded, typed edits. It supports ordinary answers, clarification, file grouping and filtering, a regional View, naming, brief changes and proposals for small sets of connected tools. Freeform creation of every possible View, complex human approval contracts and full multi-turn project synthesis remain incomplete. The progress UI reports application activity. Hosted structured answers arrive on completion. There is no unrestricted code-generation surface.

**Views and time.** Projections support assets, outputs, slots and item-level bindings. The editor exposes a subset of the declarative format. The predicate evaluator supports a bounded set of jaq comparisons and logic. Very large sources need preparation before interactive inspection. The clock shows a tentative position during a drag and resolves the project on release or after wheel settling. Live projections refresh by polling. Exact midnight repaint, pinch centring, all gesture transfers and comprehensive history comparison are outstanding. Earlier telemetry and selected advanced settings remain available to developers.

**Engine.** Current data directories retain auto.sqlite3 and the existing object and generation layout. Local filesystems need hard links. Root timestamps use milliseconds. Old evaluator binaries are not archived. Some older routes expose live state only. The legacy project-state API remains for older scripts. The desktop UI uses controls on individual tools. Some publication and execution rules are inherited from the earlier implementation. The complete power-cut durability, source lineage, revocation and pressure matrix still needs testing. Windows control uses loopback. Remote deployments need a trusted TLS termination layer.

**Rendering.** The editor combines WebGL2 with accessible browser controls. The detailed tool faces are used on canvases of up to 80 tools. Larger projects use the existing batched renderer and compact controls. The full 2,000-tool, high-refresh-rate objective and every performance budget in section 50 remain unqualified.

## Reproduce

Build from the root using the commands in [README](../README.md). For the browser checks, install Playwright for Python and Chromium. Set CHROMIUM to the browser executable when using another installation. Pass that path as a second argument to check_views.py. Use a terminal with no provider key exported. For an unattended run, redirect standard input from an empty file for scripts that start their own host. check_startup.py drives an isolated terminal on POSIX.

~~~sh
exe=bin/linux-x64/auto
python3 -B scripts/test_package.py
python3 -B scripts/check_startup.py "$exe"
python3 -B scripts/acceptance.py "$exe"
python3 -B scripts/check_assistant.py "$exe"
python3 -B scripts/rehearsal.py "$exe"
python3 -B web/tests/studio.py "$exe"
python3 -B web/tests/save_run.py "$exe"
python3 -B web/tests/collaboration.py "$exe"
python3 -B web/tests/v25.py "$exe"
python3 -B scripts/check_views.py "$exe"
~~~

For upgrade coverage, use **python3 -B scripts/check_upgrade.py PATH_TO_OLD_BINARY PATH_TO_NEW_BINARY**. The previous product’s results in [VALIDATION-2.3.md](VALIDATION-2.3.md) identify historical evidence only.

## Specification coverage

Each ID maps to the requirement in [SPEC.md](../SPEC.md). A pass covers the named scenario on this host. Untested marks a case where the full exercise remains open, including those with partial evidence below. Blocked identifies an external dependency. All cases on macOS, Linux arm64 and Windows remain untested here.

| Case | Result | Evidence or remaining work |
| --- | --- | --- |
| U01 | Untested | Home and project reopening work in v25.py. Full draft and long-chat round trips remain open. |
| U02 | Passed | v25.py drops a CSV, combines market and status rules and verifies the exact saved row IDs after reload. |
| U03 | Untested | Inspect all nine tool faces, interaction states and editors by hand. |
| U04 | Untested | River source, current reading and served value were observed. Check every edge and version type. |
| U05 | Passed | Release browser walkthrough and acceptance.py check the invalid second reading, unchanged 0.92 m and final 0.96 m. |
| U06 | Untested | studio.py covers local conversation. v25.py covers manual setup. Complete the full role handover. |
| U07 | Untested | Verify rerender through row reorder and field removal. |
| U08 | Untested | Check a three-month archive with a changed layout and restored rules. |
| U09 | Passed | check_views.py uses 390 × 844 for inspection, a scoped question, history and review. v25.py checks the initial mobile bundle. |
| U10 | Untested | Assistive technology and graphics context loss need device coverage. |
| U11 | Untested | Gauge and empty states were inspected. Compare every dial setting with typed entry. |
| U12 | Blocked | Physical Mac trackpad and Safari required. |
| U13 | Untested | Frozen and live reload passed. Repeat across rename, revocation and missing files. |
| A01 | Passed | check_startup.py covers flags, environment, saved secret, terminal, Skip, off, local and headless sessions on Linux. |
| A02 | Untested | Confirmation shows Ember. Check all four model defaults, existing choices and dispatch on a real account. |
| A03 | Untested | Switch a hosted model while the original request is outstanding. |
| A04 | Untested | The local River explanation and hosted context were checked. Repeat with live hosted inference. |
| A05 | Untested | Mobile row 5 explanation passed. Exercise a longer conversation with the live provider. |
| A06 | Untested | Unsupported local questions stay read-only. Repeat the full open-ended set. |
| A07 | Untested | Browser cancellation before dispatch passed. Repeat mid-stream with reconnection. |
| A08 | Untested | Rust rejects malformed and extra operations. Repeat injection scenarios over live search. |
| A09 | Untested | Stale edits and proposal conflicts covered. Check expiry and repeat approval after real time elapses. |
| A10 | Untested | Test field-level suppression and revocation during provider dispatch. |
| A11 | Blocked | Live OpenRouter and search qualification require authorised provider access. |
| A12 | Untested | No score gate. Price and provenance validation needs a live source run. |
| E01 | Untested | Reference binding and trigger tests passed. Repeat simultaneous changes with both client types. |
| E02 | Untested | Matching tests cover duplicates and replacement. Exercise every collection and overflow condition. |
| E03 | Untested | Diamond test verifies same-ancestor generation. Reverse delays and verify every missing partner. |
| E04 | Untested | Race wiring against execution and check the reverse route across definitions. |
| E05 | Untested | Exact input retry passed. Further missing-evaluator and restart combinations remain. |
| E06 | Untested | Transform tests cover join, JSONL, CSV and raw output. Check all encoding and preview permutations. |
| E07 | Untested | The River case passes on current data. Aged evidence remains to be qualified. |
| E08 | Untested | Branch edits, stale writes and conflict tests passed. Multiple merge bases need coverage. |
| E09 | Untested | Checkouts, conflict detection and bundle round trips passed. Verify byte-for-byte export stability for every multi-source View. |
| E10 | Untested | DST, timer replay and one-off exception tests passed. Run OS sleep and clock adjustment checks. |
| E11 | Untested | Range downloads and publication replacement checked separately. Repeat with simultaneous large readers. |
| R01 | Untested | Session, origin and access tests passed. Complete all clean-machine cases. |
| R02 | Untested | Live CLI attaches to the owner. Repeat with concurrent native hosts across platforms. |
| R03 | Untested | Two operators, private chat, sharing, camera and revocation passed. Stress reconnects during writes. |
| R04 | Untested | Opposing decisions and public links covered. Recheck restricted reviewer combinations. |
| R05 | Untested | A stale decision was rejected. Verify a replacement precisely between decision and slot swap. |
| R06 | Untested | Crash injection and uncertain provider work passed. Add pruning interruptions and power loss. |
| R07 | Untested | Cancellation and queue tests passed. Combined pressure still needs a sustained load test. |
| R08 | Untested | Backup corruption was rejected. Check one-byte live corruption across every read path. |
| R09 | Untested | rehearsal.py checks corrupt restore, restarts and resume. Complete the concurrent-load and public-read exercise. |
| R10 | Untested | Archive safety, unsafe destinations and credential handling have targeted tests. Complete all redirect and content cases. |
| R11 | Untested | check_upgrade.py covers two 2.3 projects. Interrupted migration, old credentials and conversations require more fixtures. |
| V01 | Untested | Stock check renders 29 and 31 at one moment. Verify every selection and clearing interaction. |
| V02 | Untested | Recover after a missing source and verify identity across rename and reorder. |
| V03 | Untested | Bundle and checkout tests passed. Complete the two multi-source View round trips. |
| V04 | Untested | Local predicate tests pass. Check each expression error and all selection values. |
| V05 | Untested | Local-midnight calculation passed. Exercise both frozen links through a live midnight. |
| V06 | Untested | Same-millisecond bookmark regression, invalid time and historical reload passed. Compare both instants end to end. |
| V07 | Untested | Three clock tests pass for empty, short, weekly, dense and long histories. Inspect aggregation on devices. |
| V08 | Blocked | Requires Safari and Chromium on a physical Mac. |
| V09 | Untested | Desktop tint and direct mobile link passed. Inspect each read-only control and return path. |
| V10 | Untested | Startup prompt, skipped prompt and saved key passed. Exercise the Home and chat reconnect controls together. |
