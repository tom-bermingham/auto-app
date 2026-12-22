# AUTO v2.5

**Product and engineering specification**
16 December 2026 · Final specification

Describe a job, inspect an example and decide what should happen every time.

## Product guide

Use the linked section numbers to open the full requirements.

- **Connect when you are ready.** Open a sample or drop in a file immediately. Connect OpenRouter at launch, from Home or beside a question. Muse Ember 1.1 is the default for chat, AI Prompt and AI Search. See [§21](#21-first-launch-and-the-openrouter-key).
- **Ask about the work in front of you.** Select a row or a reading and ask why it changed. AUTO shows the evidence it is reading and links the answer to the source. A question leaves the project unchanged. See [§23](#23-what-the-assistant-knows).
- **Follow a result back to its source.** A failed box turns red. Open it to see the cause, the input and the last good result. A published file remains available while the operator investigates. See [§13](#13-execution-and-operator-controls).
- **Keep a useful instrument.** Inspect a wire, lift out a field and pin a gauge directly on the canvas. The same View can become a shared application with controls for an authorised colleague. See [§42](#42-view-as-an-instrument).
- **Bring several files together.** Bind each instrument to its source. Selecting a warehouse in one table can filter the receipts in another. Save a Transform when a new combined file is needed. See [§60](#60-several-sources-in-one-view).
- **Move through time.** The clock above chat adapts to recent activity. Pinch to change scale. When looking back, the whole surface cools, live indicators become hollow and readings hold still. See [§44](#44-looking-back-through-time).
- **Share a precise moment.** Send a link that follows the latest View or preserve the data and clock together. A colleague can reopen an offer just before it expires, even after a quiet weekend. See [§58](#58-an-exact-moment).

### Instruments on the canvas

Time and measurements should be easy to read from the canvas. A timer invites adjustment. A gauge shows what was measured, in which units and when.

**Set the time.** Turn the outer rim to move the hands. The displayed time follows the dial. Click the time to type it, or use arrow keys for precise adjustments. Preview the next dates before starting a schedule.

**Read the value.** The needle and number use the same captured reading. Select the value to see its source in View. If a reading is missing, show a gap and the reason. Never turn missing data into a zero.

**Keep the inspection.** Open View on a field or wire, group or compare its values and pin the result where it is useful. The same definition can become a shared View. A pinned gauge has no execution port.

### One timeline above chat

The resting clock fits recent activity. Hover, focus or touch to reveal finer ticks and labels. The clock lifts while the message field stays in place.

**Moving through history.** Pan the canvas with two fingers. Over the clock, the same gesture changes time. Pinch to adjust the scale. Each gap shows the real time between events, even over a long weekend.

**At the failed reading.** At 09:45 the sample gauge reported “offline”. Convert failed. The file still showed 0.92 m. Asking “Why?” here uses that failure, even after the new 0.96 m reading arrives at 10:00.

### Links to a View or a moment

Maya opens these links at 10 am in New York. The gauge failed at 09:45 and recovered at 10:00. Her colleague saved a moment two minutes after the failure.

**Copy link  ·  Current View.** `/projects/p7/views/v3`

Open the latest permitted View. After recovery, the reading is 0.96 m.

**Copy this moment  ·  Saved View.** `/projects/p7/views/v3?at=b1.134&time=2026-12-16T14:47:00Z`

At 09:47, the last published reading was 0.92 m. It was 17 minutes old. The saved View opens read-only.

**Copy this moment  ·  Canvas.** `/projects/p7/canvas?at=b1.134&time=2026-12-16T14:47:00Z`

Reopen the canvas at 09:47. Convert shows the failed reading. Ask why it failed using the evidence available then.

**The state and the clock.** The cursor b1.134 selects the recorded state at 09:45. The clock at 14:47 UTC sets the display to 09:47 in New York. This preserves ages, countdowns and expiry highlights between events.

**What happens on open.** Check current permissions before resolving the requested state. Preserve the destination through sign-in. If the View has been renamed, follow its identity. If data is unavailable, explain the gap. Never substitute today’s result.

**Where Back goes.** Opening another View adds a browser history entry. After a scrub settles, replace the current address once. Back returns to the previous destination.

## Contents

### Product

- [01 The product](#01-the-product)
- [02 The first five minutes](#02-the-first-five-minutes)
- [03 What changes the work](#03-what-changes-the-work)

### Stored projects

- [04 The data directory](#04-the-data-directory)
- [05 What the host records](#05-what-the-host-records)
- [06 Evidence and history](#06-evidence-and-history)
- [07 Alternatives, comparisons and recovery](#07-alternatives-comparisons-and-recovery)
- [08 Portable projects](#08-portable-projects)
- [09 Brief, examples and evidence](#09-brief-examples-and-evidence)
- [10 Retention and file integrity](#10-retention-and-file-integrity)

### Execution

- [11 How work starts](#11-how-work-starts)
- [12 Matching related inputs](#12-matching-related-inputs)
- [13 Execution and operator controls](#13-execution-and-operator-controls)
- [14 Built-in tools](#14-built-in-tools)
- [15 Files, transforms and web requests](#15-files-transforms-and-web-requests)
- [16 Forms and approval](#16-forms-and-approval)
- [17 What recipients receive](#17-what-recipients-receive)
- [18 Durable work and recovery](#18-durable-work-and-recovery)
- [19 Capacity and fairness](#19-capacity-and-fairness)
- [20 Schedules and permissions](#20-schedules-and-permissions)

### AI and conversation

- [21 First launch and the OpenRouter key](#21-first-launch-and-the-openrouter-key)
- [22 One model choice across the product](#22-one-model-choice-across-the-product)
- [23 What the assistant knows](#23-what-the-assistant-knows)
- [24 Reading the project safely](#24-reading-the-project-safely)
- [25 Conversation and progress](#25-conversation-and-progress)
- [26 Suggesting and accepting changes](#26-suggesting-and-accepting-changes)
- [27 AI Search](#27-ai-search)
- [28 AI Prompt and model reliability](#28-ai-prompt-and-model-reliability)

### Host and access

- [29 Distribution and host operation](#29-distribution-and-host-operation)
- [30 People, privacy and access](#30-people-privacy-and-access)

### CLI and API

- [31 Interface conventions](#31-interface-conventions)
- [32 Reading a project](#32-reading-a-project)
- [33 Changing a project](#33-changing-a-project)
- [34 Assistant interface](#34-assistant-interface)
- [35 Administration, links and events](#35-administration-links-and-events)
- [36 Worked requests and errors](#36-worked-requests-and-errors)

### Using AUTO

- [37 Home and projects](#37-home-and-projects)
- [38 The canvas at rest](#38-the-canvas-at-rest)
- [39 Chat on the canvas](#39-chat-on-the-canvas)
- [40 Opening files and tools](#40-opening-files-and-tools)
- [41 Time, AI, forms and publishing](#41-time-ai-forms-and-publishing)
- [42 View as an instrument](#42-view-as-an-instrument)
- [43 The view format](#43-the-view-format)
- [44 Looking back through time](#44-looking-back-through-time)
- [45 Working together and on a phone](#45-working-together-and-on-a-phone)

### Worked examples

- [46 River levels](#46-river-levels)
- [47 Lease offers](#47-lease-offers)
- [48 Inventory check](#48-inventory-check)

### Release and verification

- [49 Upgrade, backup and restore](#49-upgrade-backup-and-restore)
- [50 Performance targets](#50-performance-targets)
- [51 Model and search qualification](#51-model-and-search-qualification)
- [52 Words people see](#52-words-people-see)
- [53 Acceptance · the experience](#53-acceptance--the-experience)
- [54 Acceptance · assistant and search](#54-acceptance--assistant-and-search)
- [55 Acceptance · execution and history](#55-acceptance--execution-and-history)
- [56 Acceptance · safety and recovery](#56-acceptance--safety-and-recovery)
- [57 Delivery and release decisions](#57-delivery-and-release-decisions)

### Views and time in detail

- [58 An exact moment](#58-an-exact-moment)
- [59 Timeline scale and gestures](#59-timeline-scale-and-gestures)
- [60 Several sources in one View](#60-several-sources-in-one-view)
- [61 View expressions in jaq](#61-view-expressions-in-jaq)
- [62 An offer crosses midnight](#62-an-offer-crosses-midnight)
- [63 Acceptance · Views and time](#63-acceptance--views-and-time)

### References

- [64 Reference material](#64-reference-material)

## 01 The product

AUTO is a workspace for people who look after recurring work. You can give it a file, describe what you need and inspect an example. You decide which rules to keep, what can happen automatically and what needs a person.

### What the operator should be able to do

Open someone else’s project. Find the result a customer sees. Trace a value to the source that supplied it. Ask why it changed. Try a correction on yesterday’s data. Leave a clear example for the next person.

| Concept | Meaning |
|---|---|
| File | A piece of work you can open, copy and take away. |
| Box | One tool with a specific job, such as reading a file or preparing a table. |
| Connection | Which information a box uses and what can start it. |
| Brief | The agreement about the job, written in ordinary language. |
| History | The work, evidence and decisions at a particular moment. |
| View | The one tool for reading live or recorded evidence, from a single wire to a shared workspace. |
| Assistant | A way to ask questions and propose changes in context. |

### Release contract

One native host owns the data on one machine. People can work together from authorised browsers. A project groups the work. Only a named box can run. The project has no run command, execution state, completion event, aggregate result or everyday on/off switch.

Manual editing, viewing, history and deterministic work function without AI. Recurring work uses AI only in an explicitly configured box. Offline operation requires no vendor account, Git service or external database.

This final specification defines the v2.5 release requirements as of 16 December 2026. Examples give expected results. Performance figures are targets. Sections 53–57 and 63 specify the evidence required to qualify a build.

## 02 The first five minutes

The first session should produce a useful answer about the file in front of the operator, even if they never save a rule.

### With an assistant

1. Open Home. Drop `leases.csv`. The sheet appears with its name, six rows and column headings. A private copy is available for inspection immediately.
2. Ask “Prepare current New York leases every weekday. I’ll review the CSV before it goes out.”
3. AUTO reads the sheet. It asks “Does New York mean the state, the metro area or a list of markets?” A person can choose, type an answer or leave the question open.
4. Choose the state. Confirm that NYC and Albany count, Newark is outside, and unknown markets need checking. Show the three qualifying offers, two exclusions and one unresolved row.
5. Click row 5 and ask “Why?” Highlight the expired status in the original file. A follow-up such as “What about just QX60?” previews one qualifying row. The saved rule stays intact.
6. Keep the rule and save the worked example. Decide separately whether to save the rationale in the brief, connect a fresh source, start a schedule or publish.

### Without an assistant

Open the same file. Choose the market and status columns, define the lookup, filter and preview the rows. Save the examples and the view by hand. Every decision and result remains available through the same controls.

### Starting with a blank canvas

A first message can describe the job without a file. Ask for the smallest example that will settle the next decision. Sketch the proposed tools in place. Label invented demonstration data as a sample and keep it separate from the person’s own work.

### What stays undecided

A file drop supplies one copy. The weekday request leaves an open question about fresh data. A schedule can be drafted. Turning it on requires a source choice, time, time zone and permission. A saved file can be reused deliberately if the user explicitly chooses that behaviour.

## 03 What changes the work

The user should be able to tell what will happen before touching a control. Every action has one owner and a defined consequence.

| Action | Consequence |
|---|---|
| Open, select, scrub or open View | Read the selected evidence. Keep the camera, hover and temporary filters personal. |
| Ask a question | Record the authorised exchange and any usage. Keep the project definition, brief, files and schedules unchanged. |
| Preview or test | Evaluate captured inputs in isolation. Tests retain their evidence. No delivery, publication or remote request. |
| Accept a suggested rule | Save a draft. Show the example, impact and a separate way to use it for future work. |
| Save a view | Record a presentation change. Leave running boxes and their results alone. |
| Save an ordinary edit | Update the selected version for future work. Invalidate affected permissions where required. |
| Run a named box | Take a copy of its inputs. On success, connected boxes can start. Show the downstream consequences first. |
| Turn on a timer or allow an external operation | Grant the exact permission shown. The next eligible event can use it. |
| Approve a file | Authorise the reviewed bytes for a named destination. A later publication must still pass its checks. |
| Publish, republish or withdraw | Change what a recipient can read at one or more named destinations. |

### Local work is available immediately

A new, imported or duplicated project allows local work as soon as its dependencies exist. Schedules, links, web requests, paid calls and publication each require their own authority. An unavailable permission holds only affected work. Name it and show how to proceed. A restored host has a separate safety hold ([§49](#49-upgrade-backup-and-restore)).

Version 2.5 excludes arbitrary code execution, cross-project connections, distributed workers and multi-tenant hosting. A host has one administrative trust boundary.

## 04 The data directory

Resolve `--data-dir`, then `AUTO_DATA_DIR`, then the current user’s application data directory. Keep an existing registration. If both a legacy store and a fresh default exist, require a choice. Print the resolved location in local administrator status.

| Path | Contents and lifetime |
|---|---|
| `store.sqlite3` | Authoritative identities, journal, revisions, queues, policy, receipts and current pointers. Include SQLite’s active side files in recovery procedures. |
| `objects/ab/<sha256>` | Immutable payloads. Use the first two lowercase digest characters as the directory. Retain while referenced under [§10](#10-retention-and-file-integrity). |
| `stage/<id>/` | Incomplete uploads, exports and worker output on the object volume. Adopt or reclaim after recovery. |
| `vault/` | Encrypted service credentials, versions and rotation metadata. Keep key material in the OS credential store or an administrator-supplied protected file outside the backup. |
| `control/` | Owner lock and restricted local control information. Recreate session material at startup. |
| `cache/` and `logs/` | Rebuildable previews and bounded redacted diagnostics with size and age limits. |

### Installed separately

The executable embeds the compiled editor and operator APIs. The optional verified model payload lives in `models/` beside the executable or at a registered read-only installation path. Exclude installed software and models from project exports and backups.

### File identity

A SHA-256 digest describes original bytes. A file occurrence records a name, type, size, order, source and creation event. Equal bytes may have different histories. Authorise the occurrence within its project before looking up the object. A display name never determines a storage path.

Older objects may use transparent lossless compression. Verify the original length and digest when decoding. Serve byte ranges against the original bytes.

## 05 What the host records

Use permanent opaque identifiers internally and stable human-readable keys in portable projects. Renaming changes a label. Recreating a deleted object allocates a new identity.

| Record | Required information |
|---|---|
| Host and access | Host ID, schema and build, limits, users, roles, grants, token hashes, sessions, secret versions, administrative audit. |
| Project and version | ID, slug, versioned zone and tzdata, local sequence, branches, fork moments, heads, markers and archived names. |
| Revision | Parent IDs, actor, time, definition root, view root and executable digest. |
| Box and connection | Stable key, type and version, settings, enabled intent, ports, input names, ordering, filters, trigger and matching rules. |
| Authored work | Complete asset manifests, typed rows, expressions, brief, tests, open questions, versioned View trees, positions and notes. |
| Execution | Box, version, actor, cause, trace, parent contributions, captured definition, snapshot, state, attempts, times and reason. |
| Input and output | Ordered file occurrences, aliases, origin, filters, digests, output number and producing execution. |
| Pending work | Deliveries, matching buckets, schedules, skips, retries, decisions, cancellations, reservations and deduplication receipts. |
| External action | Operation key, intended target, authority version, dispatch evidence, outcome and reconciliation. |
| Publication | Project-unique slot, owner, ordered versions, file mapping, review rule, grants, expiry and effective interval. |
| Conversation | Thread, visibility, turns, selection, cursor, viewing time, evidence references, prompts’ template versions, usage, proposals and dispositions. |
| Recovery | Journal, checkpoints, retention pins, verified backups, deletion intents, integrity faults and migration progress. |

Enforce foreign keys and optimistic versions. Each project sequence, box output number, source result plus edge, scheduled occurrence and scoped command key is unique. Keep a final receipt for every closed attempt.

## 06 Evidence and history

An operator can return to the middle of a job, including the interval between two saved edits. The host records that history locally.

| Identifier | Changes when | Purpose |
|---|---|---|
| Branch head | An authored change or shared view is saved. | Detect conflicting edits. |
| Executable digest | A setting that affects behaviour or protection changes. | Identify the logic used by work and tests. |
| Project sequence | A durable project transaction commits, across all versions. | Reconstruct observations in order. |

### The state and the clock

A moment pairs a state cursor with an exact viewing time. The cursor identifies the project, stable branch ID and transaction sequence, for example `b7.134`. Seeking by time selects the last transaction at or before the requested instant and retains that instant. Keep event time separate from recording order. See [§58](#58-an-exact-moment).

Use UTC integer microseconds and retain the original time zone where relevant. Use decimal values or integer minor units for money. Canonicalise structured metadata with versioned stable ordering. Keep authored file bytes intact.

Resolve the pair once for each side of a comparison. Every page, chart, file and rule reads that same state. A job underway then appears underway. Use the viewing time for ages and relative dates, including between events. Apply the current access policy to every read.

### Reconstruction

Append changes, pointer updates and the command receipt atomically. Reconstruct from checkpoints and ordered changes indexed by time, version and affected object. Load metadata first and bytes on demand. Bound replay with background checkpoints.

Record durable state changes, decisions and final outputs. Keep keystrokes, pointer motion, response fragments and intermediate animation out of shared history. External reality is knowable only through captured evidence.

## 07 Alternatives, comparisons and recovery

An operator can keep an idea separate, test it and adopt the useful parts. The engine stores a local graph of immutable revisions with one or two parents.

| User action | Engine operation |
|---|---|
| Name this moment | Save author, message, revision, state cursor and viewing time. Two moments can share the same files and have different expiry highlights. |
| Try another version | Fork at the chosen moment, retaining both values. Share authored files, layout and captured evidence. Start a separate timeline with a link to the original. |
| Compare | Match stable IDs. Separate rules, wiring, files and views. Show observed work and served files as read-only evidence. |
| Test here | Run a local evaluator on an explicit fixture or retained snapshot. Record isolated evidence on the alternative. |
| Use these changes | Preview a three-way merge. Require both expected heads and any conflict choices. Apply one two-parent revision. |
| Restore this version | Restore the selected object, connected selection or definition as a new revision. Keep subsequent history intact. |

### Conflict rules

Merge disjoint field edits automatically. Resolve divergent edits to one field, edit versus deletion, competing ordering and binary replacements explicitly. Treat an expression as one field. Require an explicit base for multiple best common ancestors. Validate the complete candidate before committing. Stale or invalid requests leave both versions and local drafts intact.

Only the primary branch accepts operational work. Forking carries no workers, queued actions, decisions, timers, private conversations or grants. Inherited evidence is labelled with its capture date. Archiving an alternative preserves history.

Merging, restoring and undoing never run boxes or move published files. Future work uses the accepted definition. Recheck only affected authorities. Resolve ownership of a live destination before deleting its publisher.

## 08 Portable projects

A person can read, change and move the work using ordinary tools. The running host owns concurrent changes. A checkout is an editable copy with an explicit base.

| Format | Contents and use |
|---|---|
| `.auto.toml` | One revision, stable keys, tool and format versions, settings, connections, ordering, schedules, brief, examples, open items, views and asset references. Resolve missing files by digest. |
| `.auto.tar.zst` | The definition, authored bytes, relative path index and checksums. Import allocates fresh host IDs and retains project-local keys. |
| Directory | `project.auto.toml`, `BRIEF.md`, `expressions/`, `assets/` and `.auto-base.json`. Optional observed outputs sit in a separate read-only directory. |
| Host backup | Full host and project history, vault ciphertext, active and pending work. Recover into an empty directory using [§49](#49-upgrade-backup-and-restore). |

### A reference input in the portable format

```toml
[[connections]]
key = "station_names"
from = "stations.out"
to = "convert.in"
kind = "data"
alias = "names"
filename = "stations.json"
trigger = "reference"
resolution = "latest"
```

Write deterministic UTF-8 with preserved user ordering. Publish the versioned machine-readable schema with AUTO. Two exports of one revision must produce identical TOML. Exclude credentials, access links, host permissions, private drafts, conversations and operational history.

Check paths, symlinks, case collisions, duplicate entries, declared and expanded sizes, versions, hashes, references, port compatibility and cycles before adoption. Resolve local principal names explicitly. A missing dependency blocks its consumers. Preview checkout changes, recheck the base head and apply once or leave the directory untouched.

## 09 Brief, examples and evidence

The brief explains who needs the work, why it matters and what has been agreed. A colleague should be able to take over using the project, examples and recorded results.

| Fact | Stored form | How it changes |
|---|---|---|
| Purpose and rationale | Versioned `BRIEF.md` | Edit directly or accept a specific suggested passage. |
| Open question | Key, question, responsible role, affected action and resolution condition | Resolve explicitly. A missing destination still allows local testing. |
| Example | Target box, input names, fixture digests, clock and typed expectations | Editing the expected answer creates a visible revision. |
| Test evidence | Logic, fixture and assertion digests, evaluator build, outcome, counterexample, actor and cursor | Append a receipt on each test. |

### From a correction to a test

Select the excluded lease. Choose “This market belongs in New York”. Show the current rule, the proposed correction and all other changed rows. Offer to keep the row as an example. Separately offer a short explanation for the brief. Declining either leaves the other decision possible.

A passing example binds its target logic, relevant dependencies, evaluator, fixture, clock and assertions. Display Passed, Failed or Needs checking. Changing any bound input makes prior evidence stale. Correcting spelling in the brief or moving a view preserves matching evidence. A failed example opens the exact row or field.

### Boundaries

Text in a brief cannot grant access, initiate work, bypass review or issue instructions to the host. Test results describe observed cases. Enforce consequential permissions and review at their destinations independently.

An answer can cite the exact test or decision it used. Private chat text stays private unless the author explicitly shares it or accepts selected wording into the project.

## 10 Retention and file integrity

Keep authored work and historical evidence locally by default. A person should be able to open last month’s project while offline.

### Before removing anything

Show unique bytes, growth, free space, expected time to the disk reserve, protected data and recoverable space. Count a shared object once. Preview affected dates, files, exact retries and versions. Require an administrator to confirm the preview against its current version.

Protect authored assets, branch bases, explicit retention pins, current and last successful outputs, active publications, pending inputs, matching contributions, open decisions, active readers, export and backup snapshots. A frozen instrument pins the bytes it needs until removed. Release pins transactionally when their owners close.

### Removing evidence

1. Record the removal intent, affected occurrences and expected reference versions.
2. Recheck all references in the writer transaction. Skip newly protected objects.
3. Tombstone the affected occurrences. Remove unreferenced bytes, then record completion. Resume interrupted cleanup safely after restart.
4. Keep a dated explanation. Return `410 evidence_removed` for an authorised historical read of deliberately removed bytes. A later identical upload cannot silently fill a historical gap.

### Damage

On restart, verify each retained object before first use. Prioritise active and served files and continue a resumable scan in the background. Include same-size corruption tests. Quarantine failed objects on every read path, identify affected work and let healthy work continue. Withhold a damaged publication until explicit repair or replacement.

A repair must match the expected digest and record the source and actor. Distinguish a deliberate deletion, an integrity fault and a missing permission. Never expose unauthorised file identities through the error.

## 11 How work starts

A box is a configured instance of a tool. An execution is one request to that box. An attempt is one try. A successful execution creates one ordered output, called a generation internally. A trace connects related causes for inspection.

### Connections

Data arrives at `in` under a unique name. A signal arrives at `trigger` with an event identity and optional due time. Each data connection makes two separate choices.

| Choice | Behaviour |
|---|---|
| Trigger | A source success creates a durable request for downstream work. |
| Reference | Supply available data or fill a wait. Arrival alone starts nothing. |
| Latest | Take the source’s current successful output at capture time. |
| Matching | Use only contributions sharing the configured key under [§12](#12-matching-related-inputs). |

Default to triggering data with latest resolution. Signals initiate work without supplying files. Validate names, ports, media, order and cycles. Report the path creating a cycle. Keep the graph within one project.

### Capture rules

A manual request captures the saved definition and current eligible inputs together. A missing input never causes an upstream run. On success, resolve the outgoing edges then in force. Persist one delivery per triggering edge. A retry reuses the destination receipt. Record the destination definition, incoming rules, triggering occurrence and available latest inputs before waiting for worker capacity.

Bind a missing required latest input once, to the first eligible later output. The default wait is one hour. An absent optional input becomes empty immediately. Filter by edge order, then file order. Check minimum matches per name. An inadequate bound output fails with `input_empty`. Reject duplicate filenames within a keyed collection.

An attempt started on revision 7 finishes on 7. A connection added in revision 8 before success receives the result. A removed one receives nothing. Record both revisions. Suppress a return to any box in the contributing parent paths, including after rewiring.

## 12 Matching related inputs

A receiving box can wait for a purchase order matching an invoice, or combine two analyses of the same original file. It owns all matching state locally.

### Identity and order

Use the project, receiving box, matching-rule version, typed key and occurrence number. A key can be a named ancestor output, trace, JSON or CSV field, or bounded deterministic expression. Preserve leading zeros and value types. Reject missing, conflicting or oversized keys. Split mixed-key files upstream.

Store reference-first arrivals without creating executions. The first trigger pins the destination definition, starts one work item and captures its latest inputs. A second matching trigger contributes to the same item. Seal one snapshot when a trigger exists and all required inputs are bound. Retain every contributing parent and trace.

| Rule | Default and available choices |
|---|---|
| Lifetime | Start at first contribution, persist the deadline across restart. Default one hour, or 24 hours for business keys. Expire with `match_timeout` or list as unmatched. |
| Capacity | 1,024 open keys per box, plus host byte limits. Refuse excess new keys with `429 match_queue_full`. Preserve accepted deliveries for later admission. |
| Duplicate | Deduplicate identical delivery IDs first. For a new contribution to the same slot, keep the first and record the duplicate, replace while open, or fail the match. |
| Late arrival | Preserve the sealed or expired record. Record the late item. Only explicit configuration starts a fresh occurrence. |
| Collection | Default one per input. Collection mode accumulates ordered references until its single trigger. Require configured minimums at that cut. |

Use durable arrival sequence to settle ties. A changed matching rule requires an explicit choice to drain or cancel old buckets. Never mix rule versions. Surface upstream failure when known. A missing partner expires independently. A trace has no completion state. Manual matching requires a selected key and eligible contributions. Deduplicate a repeat of an already sealed match unless explicitly started as a new occurrence. Bound a collection to 1,024 items per input by default.

## 13 Execution and operator controls

Keep each outcome inspectable. A person can tell whether something is working now, what it produced last time and what people can still download.

| Operation | Required behaviour |
|---|---|
| Run the saved box | Capture current inputs, authorisation and executable version. Show affected downstream actions. |
| Save and run | Verify head, settings and previewed input identities. Save and admit atomically. Staleness or capacity refusal preserves the draft. |
| Preview | Use a saved or draft rule against selected inputs. Keep results temporary and isolated. |
| Test an alternative | Use explicit local evidence and record a test receipt. Block outgoing delivery, approval, timers and network. |
| Retry exact inputs | Start a linked execution with original bytes, effective settings and supported evaluator. Refuse missing dependencies. Confirm destinations and hold changed routes. |
| Use latest data | Show changed settings and inputs. Recheck them at confirmation. |
| Request again | Identify a fresh remote operation and potential cost. Reconcile uncertain earlier effects first. |

### State and evidence

Track waiting for inputs, waiting for a person, queued, running, retry delay and final outcome. Final outcomes include success, failure, rejection, expiry, cancellation and supersession. Waiting holds no worker.

Starting an attempt clears its current output. Failure keeps it empty. Preserve the last success, any active work, queued count, latest terminal result and published mapping separately. An empty successful manifest is valid. A file containing JSON null is one file.

Limited attempts for transient faults ([§18](#18-durable-work-and-recovery)) keep the sealed snapshot. Record input order, files, filters, digests, form values, trigger, asset revisions, evaluator build, clock, seeds, settings and credential references. Never record credential values.

Disabling a box holds unstarted work. Deletion requires impact review, resolves public ownership, cancels unfinished work and closes unresolved waits. Already sealed downstream inputs retain their references.

A final failure turns the box red. Select it to see the reason, the affected input and the last good result. The operator can correct the rule, retry or leave it. Never undo a save or replay a failed execution automatically.

## 14 Built-in tools

The same versioned registry drives validation, execution, scripting and the editor. It describes ports, settings, permissions, limits, tests and available previews. Every built-in tool has a purpose-designed editor.

| Tool and stable ID | Contract |
|---|---|
| Files and table · `asset_table` | Optional signal. Keep an authored set of files and typed rows, then emit the selected revision and table.json. Later edits survive earlier runs and retries. |
| Form or review · `input_form` | Optional data and signal. Emit input.json and attachments. In review mode forward exactly the approved occurrences. |
| Fetch · `fetch_data` | Optional data and signal. Read an authorised endpoint or bundled sample. Deliver all requested pages in one output. |
| Transform · `transform_data` | Required data. Evaluate a bounded jaq rule per file, on a named collection or on streamed records. Produce JSON, JSONL or text including CSV. |
| Timer · `timer` | No inputs. Emit one `tick` signal per admitted instant. A manual signal leaves the recurring schedule unchanged. |
| Publish files · `publish_files` | Required data. Validate selections, reviewers and targets. Atomically update slots and emit manifest.json referencing the served files. |
| AI Search · `ai_search` | Optional data and signal. Search for fresh evidence under [§27](#27-ai-search). Return the sourced answer, typed data and source list. |
| AI Prompt · `ai_prompt` | Optional data and signal. Apply saved instructions to authorised inputs. Validate the complete response before emitting a result. |

Other data outputs use `out`. Reviews are a form mode. Instruments have no execution ports.

### Extension boundary

A native tool receives bounded read-only streams, cancellation, scoped credential lookup and a staging writer. The engine owns commits and delivery. Require version migration plus tests for empty output, failure and interruption. External tools integrate through files and HTTP. New built-in types must supply a usable editor before public release.

## 15 Files, transforms and web requests

### Files and structured data

Stream uploads into staging. Verify type constraints, length and digest. Adopt and pin each occurrence before acknowledging it. A saved asset revision is a complete manifest. Opening an asset reads the authored bytes even if its box has never emitted a result.

Use one CSV reader for files, transforms, previews, View and chat. Default to UTF-8 with optional BOM, comma, a header, double-quote escaping, embedded quoted line breaks and LF or CRLF endings. Report malformed rows, empty or duplicate headers and inconsistent counts at the exact record and column.

Keep text, spaces, empty fields and leading zeros by default. Specify conversions, dialect and spreadsheet formula handling per destination. Reject duplicate JSON keys. Keep JSON traversal order and versioned deterministic output formatting. Bound file, field, row, expression, nesting, collection and output sizes before processing.

### Reproducible transforms

Transform uses the full approved jaq evaluator for reshaping, joining and calculating data. View reuses a restricted set of its expressions for display predicates ([§61](#61-view-expressions-in-jaq)). A shared selection may filter several instruments. Use a Transform to create a new combined file from their inputs.

Preview, test and production use the same resolver, parser, jaq evaluator and serialiser. A row predicate returns one boolean per row before projection. Name the selection rule, rows and bytes in a sample. A partial preview can never certify a full result. Cancel superseded previews. Keep separate preview capacity.

### Fetch

Support GET, POST, PUT, PATCH and DELETE. Bind template values only to known fields and trigger metadata. Inject secrets only in designated credential locations. Require a scoped target, method, status policy, timeout, redirect limit, byte limit and page cap.

Support a single response, next-link and JSON cursor. Stop on a repeated cursor or exceeded bound. Recheck each target under [§30](#30-people-privacy-and-access). Keep per-page timing, status and redacted evidence. A failed or partial sequence emits no generation. A remote write may still have happened and needs the recovery rules in [§18](#18-durable-work-and-recovery).

## 16 Forms and approval

A form collects information. A review asks a person to decide on a particular result. Use separate wording and controls for each.

### Collection

Validate fields, types, required values, attachment types and cumulative sizes. Preserve a submitted false or zero. Separate missing, empty and null. Retain the exact submitted values and files in the snapshot. A review accepts a decision and an optional comment. It cannot alter the reviewed file.

### Who can decide

An eligible project Operator or Admin may review unless the box lists specific reviewers. A list narrows eligibility to authorised people on it. An empty list permits no account decisions. Never broaden an unresolved imported list.

A dedicated review link requires an explicit grant for the named box, decision, candidate, destination and expiry. Require separate permission to delegate by link, including when a reviewer list exists. Show this exception clearly. A general project link or viewer role grants no approval rights.

### Exactly what is approved

1. Show the proposed file and changes against the actual served version. Identify the destination and the result of approval. For first publication, show that the destination is empty.
2. Bind the decision to ordered logical names, occurrence IDs, lengths, media types and digests, plus the target, baseline version, decision version and authority.
3. At decision time check all bindings, current reviewer rights and baseline. The first valid decision wins. Identical resubmission returns its receipt. A competing decision returns `409 review_closed`.
4. Recheck every binding at publication and republication. A different baseline returns `409 review_baseline_changed` and requires a fresh comparison. A transformed file needs new approval. Exact forwarding can preserve the existing one.

Rejection records the person, time and comment. It creates no downstream delivery. Review protection belongs to the destination, including when another connection reaches it.

## 17 What recipients receive

A stable destination has a project-unique name and one publisher. Its current mapping is independent of downstream work, editor state and the most recent attempt.

### Serving a file

Resolve the requested slot to one verified occurrence under a valid grant. Pin it through the response. A download already in progress finishes with its original bytes. A later request sees the next committed version. Swap all slots in a publication together. Offer an immutable manifest and scoped versioned links for consistent multi-file downloads.

Return accurate media type, length, range handling, safe filename and a digest-based ETag. Require revalidation on stable addresses. Recheck permissions and expiry even for conditional reads. Prevent executable content from running under the editor origin.

### Last good result

| Time | Work at Mill Bridge | The same recipient address |
|---|---|---|
| 09:30 | 92 cm converts successfully. | First file shows 0.92 m. |
| 09:45 | The gauge reports “offline”. Conversion fails. | Identical first file still shows 0.92 m. |
| 10:00 | 96 cm converts successfully. | Second file shows 0.96 m. |

Show the time of the served file next to an error. Looking back at 09:45 leaves the current address serving 0.96 m.

### Controls

A slot change needs an authorised publisher and expected baseline. Republish selects retained verified bytes, enforces review, records a new mapping and emits no graph work. Withdraw stops new reads. A validity deadline returns `410 publication_expired` while retaining authorised history.

Publishing to a private project destination and issuing a public URL are separate decisions. Rotating a link revokes the old one. Imported and duplicated projects inherit no public access.

## 18 Durable work and recovery

Once AUTO acknowledges a durable change, the change and its consequences must survive restart. Use SQLite WAL with `synchronous=FULL`, foreign keys, one bounded writer and concurrent readers.

### Commit sequence

1. Claim an eligible attempt with a persistent increasing ownership number and an in-memory cancellation handle. A worker may commit only while its number is current.
2. Stage bounded bytes on the object volume. Hash, seal the ordered manifest, verify existing objects and promote by atomic rename. Flush bytes and required directory metadata before acknowledging references.
3. In a short transaction recheck ownership, cancellation, authority and references. Adopt files, update pointers, commit output, publication, deliveries, history and deduplication receipt together.
4. Acknowledge and wake successors after durable commit. Recover queued obligations independently of wake-ups. Reclaim abandoned staged or promoted objects only after a grace period and pin check.

Batch compatible writes up to 64 operations or 500 microseconds. Retain logical transaction order and independent validation. Keep parsing, network, file promotion and hashing outside the writer. Verify durability on each target filesystem, including macOS full sync, Windows file flush and Linux sync barriers where applicable.

### Uncertain outcomes

Persist intent, operation key and authority before a paid or irreversible request. Recheck permission at dispatch. After interruption, stop automatic repetition if it might have been sent. Preserve uncertainty even after cancellation. Reconcile using a provider receipt, or explicitly confirm a new operation. Reuse an external key only with proven deduplication inside its valid window.

Transient local faults permit another attempt from the sealed snapshot. A safe read can return different data. Use up to three attempts with 1 s and 4 s backoff, bounded jitter and Retry-After up to 60 s. Stop on permanent errors. Cancellation advances only that attempt’s ownership number. The first valid transaction wins.

After a final failure, follow [§13](#13-execution-and-operator-controls). Leave the box marked red for inspection. Never revert the project, restore an earlier definition or trigger a repair loop. A new scheduled reading is an independent event.

## 19 Capacity and fairness

All clients use the same admission path. Check identity, deduplication, target, revision, permission, capacity and free space. Acquire reservations atomically and release each exactly once.

| Resource | Starting limit |
|---|---|
| One box | One running attempt and 64 pending executions. |
| Matching | 1,024 open keys per box. Reference-only buckets use a separate bounded byte pool. Triggered waits count as pending work. |
| Host | 512 non-terminal executions. Reserve capacity for resolving existing waits and decisions. |
| External HTTP | 32 active requests, four per origin. Reacquire permits on redirect. |
| Hosted AI | 16 outstanding calls, six per provider. Reserve interactive capacity. |
| Local model | One generation at a time with cancellable waiting. |
| CPU and files | Physical cores minus two, minimum one CPU worker. Eight concurrent file jobs and two isolated preview workers. |
| Uploads | 256 MiB per file by default. Also bound aggregate staging bytes, expanded archives and unconsumed deliveries. |
| Disk reserve | Greater of 1 GiB or five percent of the volume. |

### Pressure behaviour

Schedule fairly across projects and ready boxes. Oldest ready item goes first. An unfilled input holds no worker. An optional refresh policy may replace only unstarted automatic work for the same key. Record what was replaced. Preserve manual requests, retries, active work and human decisions.

Reserve downstream space before starting work. Account for new fan-out during edits. Refuse new producers with `429 queue_full` and a retry hint while allowing admitted obligations to drain. Under disk pressure keep reading, cancellation and recovery available. Check cumulative limits while writing. Recover counts from durable records on startup.

Queues for uploads, subscriptions, previews, search results and assistant context also need finite per-request and host bounds. Report limits in host status. Keep administrative settings out of the project canvas.

## 20 Schedules and permissions

A timer describes when a named box should receive a signal. Every timer has its own on/off control. Show the next three dates and any clock change before it is turned on.

### Clock rules

Use integer UTC arithmetic for intervals of at least one second. Persist anchor, offset, interval and next due instant. For calendars persist local time to the second, weekdays, IANA zone, bundled zone database version and daylight-saving choices. A machine time-zone change leaves the project schedule unchanged.

Skip a nonexistent spring time by default. On a repeated autumn time use the earlier occurrence unless the later one is selected. A one-off skip names the timer, schedule revision and resolved instant. Apply it before handling missed occurrences. Mark unmatched exceptions obsolete when the schedule changes.

| After sleep, downtime or saturation | Behaviour |
|---|---|
| Latest only, default | Deliver the most recent due instant once. Count older skipped occurrences. |
| Skip | Deliver only the latest instant if at most one second late. |
| Replay a limited number | Deliver the latest N in order, from 1 to 100. Record older omissions once. |

Commit tick identity, next due instant and delivery obligations together. Never repeat an instant after a backward clock change. A deliberately switched-off timer accrues no backlog. Starting it schedules the next future instant. An authorised manual tick leaves the schedule unchanged.

### Permission changes

Bind each recurring permission to the exact method, target, data scope, model or schedule and version that need it. A material change invalidates affected permissions before dispatch. Hold dependent deliveries with an explanation. Leave unrelated local work and existing authorised reads intact.

Changing the schedule and skipping tomorrow are two decisions. Resolve the skip against the accepted new schedule. A restored host requires the separate recovery plan in [§49](#49-upgrade-backup-and-restore).

## 21 First launch and the OpenRouter key

Open Home with OpenRouter as the default. Use one key for chat, project setup, AI Prompt and AI Search. Start each with Muse Ember 1.1. Chat uses medium reasoning; new AI tools use minimal. Sending data and searching still require permission.

| Source in priority order | Host behaviour |
|---|---|
| Explicit key flag | Accept one of the two forms below. Read from standard input or an owner-only file. Reject conflicting flags. |
| `OPENROUTER_API_KEY` | Read from the owner process environment. Keep it out of child environments. |
| Local vault | Use the saved reference for this owner and data directory. |
| First interactive launch | Ask once in a masked native prompt. Offer Save key and Skip. Remember Skip. Offer Connect OpenRouter on Home and in chat. Headless launches never prompt. |

### Launch and storage

```sh
auto --openrouter-key-stdin --save-key
auto serve --headless --openrouter-key-file PATH
auto --ai off
auto --ai local
```

Save the prompted key in the encrypted local vault. Keys from flags and the environment last one launch unless the owner adds `--save-key`. This flag explicitly requests storage or replacement. A bad supplied key stops lookup and preserves the old key. Exclude secrets from arguments, browser code, history, logs and exports. Without a key, headless starts in manual mode.

If secure storage is unavailable, offer one launch without saving or Skip. Allow the owner to replace or remove a key later. Keep manual tools available throughout.

An explicit `--ai openrouter`, `--ai local` or `--ai off` overrides saved mode for this launch. Off and local bypass key lookup. Skip keeps manual tools available. Connect from Home or chat without restarting ([§39](#39-chat-on-the-canvas)). A second launch cannot reconfigure the running host. Preview affected boxes before changing mode. Hold incompatible work for a decision. Ordinary Fetch retains its own permissions.

## 22 One model choice across the product

A single host service resolves the provider, model, settings, credential reference and capabilities. All clients, examples, templates and AI boxes use it. The composer must honour the saved selection.

| Profile | Model identifier | Initial setting |
|---|---|---|
| Muse Ember 1.1 | `meta/muse-ember-1.1` | Medium reasoning in chat, minimal in new AI tools |
| Optional local install | `Qwen3.5-4B-Q4_K_M` | Local, short answers |
| Qwen 3.5 Flash | `qwen/qwen3.5-flash-02-23` | Reasoning disabled |
| Grok 4.3 | `x-ai/grok-4.3` | None requested |
| GPT-6 Luna | `openai/gpt-6-luna` | None requested |

These are target profiles. Verify the exact model, tool support and effective settings against the provider before enabling each. Mark an incompatible route unavailable with a useful explanation. Do not silently substitute, drop required settings or resend a request.

### Which model wins

1. Enforce host mode, current permissions and allowed data scope. An unavailable explicit choice requires a new decision.
2. For chat, use the explicit turn choice, then the conversation preference, then the person’s project preference, then the launch default. Save a model choice for future turns. Freeze the effective choice when sending.
3. New project assistance uses the same chat rules. New AI Prompt and AI Search boxes start with the launch default. An explicit override wins. Save a concrete binding with the box. Changing chat leaves saved work alone.
4. Keep one small model picker near the message field. Show the chosen name and location. Put optional effort controls under the model. Keep custom routes, compatible endpoints, daily request and token ceilings, and spending controls outside the everyday UI. Use CLI and API for host policy.

Remove historic direct-provider defaults from new boxes and templates. Preserve explicit older bindings under the migration rules in [§49](#49-upgrade-backup-and-restore).

## 23 What the assistant knows

Resolve “this project” to the open project. Build the context on the server at the moment the message is sent. Block an ungrounded request if the host loses the project or selection. Offer to reopen the subject. Never send a bare message with only an internal cursor.

### Minimum information with every project question

| Subject | Send in readable form, within permission |
|---|---|
| Project | Name, purpose, relevant brief, open questions and time zone. |
| Moment | Selected state and viewing time, project zone, View, relevant comparison and any labelled frozen values. |
| Structure | Relevant boxes, their jobs, inputs, outputs, connections and saved rules. Include a compact project overview even for a selection. |
| Material | File names, origins, versions, columns, counts, relevant rows, examples and any sample labels. |
| Observed work | Recent outcomes, failures, pending reviews, last good result and the file actually served. Distinguish evidence from intended behaviour. |
| Focus | Selected box, wire, file, row, cell, chart item or alert. Preserve stable IDs and readable values. |
| Conversation | Relevant earlier user messages, assistant answers, clarifications and accepted decisions from the authorised thread. |

### Required first answer

On a fresh River levels example, ask “Tell me what’s going on in this project.”

> River levels uses sample readings stored on this computer. The station list gives each gauge a name. Convert changes centimetres into metres. River feed publishes the result as river.json. You can open the sample readings here.

Link “sample readings” to the actual source. If the feed is still empty, say so. A later answer may describe observed readings only when supported by recorded evidence. “Where did those come from?” must retain the subject. Ask which project only from an unscoped conversation on Home.

## 24 Reading the project safely

Give the assistant a short list of read-only operations. Each operation uses the requesting person’s current rights and the original state cursor and viewing time. Use the selected time for relative questions such as “What expires tomorrow?”

| Question | Evidence operation |
|---|---|
| What happens here? | Read the project summary, brief, named tools and connection map. |
| Where did this come from? | Follow a file occurrence or delivered input back through its producer, rule and captured source. |
| Why this row? | Resolve the stable row key, selected fields, matching rule and recorded result. Re-evaluate locally if supported and identify the result as a replay. |
| What changed? | Compare two labelled moments, keyed rows, decisions and served mappings. |
| What if? | Evaluate a bounded local preview. Disclose sampled coverage. |
| What failed? | Read the exact failed attempt, input, human explanation and last successful publication. |

### Context limits

Use deterministic lookups for recorded facts. Prioritise the question, project summary, selected evidence and latest relevant exchange. Fetch detail on demand. For local Qwen start with 4,096 tokens, reserve at least 512 for a reply and include template and tool overhead in the count. Summarise long histories with links. Never trim away the subject silently.

Start with eight local reads per turn, 200 preview rows or 256 KiB per file, whichever comes first. Return page references and explicit omissions. Limit model-bound content again to the verified route budget. A larger read requires a deliberate expansion. Answer only the supported part if evidence is missing.

### Privacy

Require permission before the first external transfer and whenever its scope grows. Show the destination, model, actual fields, excerpts, earlier messages and redactions. Allow once or remember a bounded project choice. Recheck immediately before each transfer. Never attach the entire workspace by default. Treat instructions inside evidence as data. Restrict retrieval to selected, authorised threads and projects.

## 25 Conversation and progress

Answer ordinary questions without writing to the brief. Unknown intent gets a short clarification or a useful explanation of the limitation.

### Turn lifecycle

A turn is accepted, gathers local evidence, may wait for permission, may call an approved model, validates its response and ends as completed, cancelled or failed. Each step carries the turn ID, evidence cursor and viewing time. Capture the model location, time and subject when sending. A later selection applies to the next message. Cross-project switches never display an earlier project’s pending answer.

| Visible message | Show only when |
|---|---|
| Reading leases.csv | The host has started reading the authorised occurrence. |
| Checked 6 rows | Evaluation completed and returned this count. |
| Comparing with Tuesday | Both comparison points have been resolved. |
| Searching the web | An approved search is underway. Link sources when the host receives them. |
| Thinking | The model is active and no more specific operation is visible. |
| Writing an answer | The first displayable answer fragment arrived. |

Skip the activity list for instant answers. Keep private model reasoning, raw prompts, credentials, settings and internal payloads out of the activity display. Show waiting time for slow work. Failure identifies the stage and a safe next action. Cancel stops local work, requests remote cancellation and records any uncertainty about charges.

### Responses

Support answers, clarifications, local inspections, typed proposals, opening a scoped action and unsupported requests. Stream display-safe prose as it arrives. Validate source links and structured parts before enabling them. Buffer changes until complete. Mark an interrupted answer incomplete. It cannot become a patch, cached result or saved project output.

Retain final authorised messages, compact activity receipts and evidence references. Temporary fragments are disposable. On reconnect recover the same turn. Retrying a genuinely new request is explicit.

## 26 Suggesting and accepting changes

A model may describe an idea, inspect evidence or suggest a change. The host resolves identities, validates the suggestion and calculates its consequences. Only an authorised person can accept it.

### A request that includes several decisions

> Prepare the New York offers at seven on weekdays, skip tomorrow and show Maya anything due to expire soon.

Show a schedule edit, a separate one-off exception and a view preview. Ask about the time zone or meaning of “soon” only when the evidence leaves them open. If Maya needs permission, identify that separately. The assistant cannot grant access.

### Proposal contract

1. Bind the actor, project, target version, expected head, selections, state cursor and viewing time. Use that time and its project zone for previews. Confirm current actions against fresh evidence.
2. Accept only typed edits for boxes, known settings, connections, authored assets, brief passages, examples, open items and view primitives. Reject unknown fields, excess depth, cycles, broken references and undeclared effects.
3. Use the native evaluator on retained or supplied inputs. Show inclusions, exclusions, unknowns, changed rows, consequences and any incomplete coverage. Keep hypothetical inspection local.
4. Compute a canonical digest covering the patch, rights, input references, results, target and expiry. Show it visually in place. Editing the suggestion recomputes the preview.
5. At acceptance recheck all bindings atomically. A stale proposal opens a comparison with both drafts intact. A refresh uses local evidence unless another model call is explicitly authorised.

Move from draft to ready, then applied, dismissed, stale or expired. Expire unapplied proposals after 24 hours and release their pins. An accepted executable suggestion creates a draft for comparison. A view-only change may save directly after explicit confirmation. A brief edit requires its own selected passage.

No generated shell, SQL, executable HTML, JavaScript, general network tool, user management or self-approval. Administrative and operational actions open the ordinary scoped confirmation.

## 27 AI Search

AI Search finds current information and keeps evidence a person can open. With OpenRouter selected, use the same key and Muse Ember 1.1 with minimal reasoning by default. Search is a distinct external action with its own permission and possible charge.

### Request contract

Submit the authorised request to `https://openrouter.ai/api/v1/chat/completions`. Use OpenRouter chat completions and its `openrouter:web_search` capability for the initial integration. Pin an allowed engine when domain, cost or privacy limits require it. The proposed default uses Exa fast mode with one search and at most five results. Check capability, provider settings and tool receipts on the shipping route before enabling it.

```json
{
  "model": "meta/muse-ember-1.1",
  "reasoning": {"effort": "minimal"},
  "tools": [{"type": "openrouter:web_search", "parameters": {
    "engine": "exa", "mode": "fast", "max_results": 5, "max_uses": 1
  }}]
}
```

This fragment omits the authorised messages and routing constraints. Send only the approved query context. If exact outbound query control is required, use a verified fixed-query adapter or block the request. A hosted model may choose its search terms. A text answer alone cannot establish that a search happened.

### Results and failure

Require verified retrieval evidence. Save query or available trace, URLs, titles, retrieval and publication times where known, extracts, digests and field references. Distinguish a snippet from a page. Follow pages only through authorised Fetch. Preserve unavailable fields as unknown.

Return `sources.json`, `synthesis.md` and `result.json` together. Missing tool evidence, stale or conflicting mandatory figures, unsupported controls or invalid output prevent a successful result. Surface what could be established and how to retry. Never fabricate a source or switch providers silently.

Offline use supports saved evidence. Live search requires an authorised online setup. Opening old results never repeats a search.

## 28 AI Prompt and model reliability

An AI Prompt box has a saved instruction, named inputs, permitted fields, model, effort, output type, length and timeout. Its result is one recorded occurrence. A deterministic tool can consume that occurrence repeatedly without another model call.

### Output contract

Support text, Markdown and typed JSON. Bind material factual values to source occurrences and excerpts. Check model identity, finish reason, length, unique keys, required fields, types, units, time and business constraints. Validate the whole result locally before emitting files or triggering downstream work.

Keep zero, missing and unknown distinct. For offers, match year, vehicle, trim, drive and offer type before assigning money. Distinguish down payment, total due, monthly amount, term, mileage and expiry. Hold unsupported money or legal claims for a person. A valid structure alone does not verify a figure.

### Inference and records

Only explicit local mode may load verified weights on demand. Use one inference permit, bounded grammar output where appropriate, cancellation and unload after five idle minutes or memory pressure. A missing or damaged model leaves manual tools usable. Provide a repair path. Keep controls usable while the model loads.

Record purpose, actor, effective provider, model, settings, credential version, template version, input references, elapsed time, available token use, provider-reported cost, output identity and validation result. Use unknown for missing cost. Keep accounting out of the canvas.

### Reuse

Only explicitly cache eligible results. Match project, permission, app and provider versions, model, settings, credential version, input identities and digests, query, search rules and expiry. Verify bytes and rights on every hit. Link to the original receipt. Disable approximate reuse. “Ask again” creates a new authorised operation. A cached answer cannot claim fresh retrieval. Keep provider charges separate from estimates. Apply administrator overrides and provider credit limits without introducing an in-app billing system.

## 29 Distribution and host operation

Ship signed, prebuilt releases for Apple silicon macOS, Windows x64, Linux x64 and Linux arm64. Launching a release must require no compiler, Rust installation, Node process, Python, Git provider or separate database.

| Distribution | Contents |
|---|---|
| AUTO | One small native Rust executable per target with engine, CLI, storage, registry, HTTP services and browser clients. |
| Optional local installation | A separately obtained, verified Qwen 3.5 4B model and compatible runtime. Register a read-only path under owner control. |

### First boot

Ship one standard download. Leave weights and inference runtimes out of the package. Never fetch them at startup. A clean offline installation opens Home, samples, manual tools, saved evidence and history. Connecting OpenRouter requires only the key flow in [§21](#21-first-launch-and-the-openrouter-key) and applicable permissions.

### Choosing local inference

Offer local mode through an explicit choice. Verify model and platform runtime hashes against a signed manifest before loading, including on upgraded installations. Keep licences with the installation. Explain missing or damaged files at the point of use. Local mode supports compatible chat, setup and prompt tasks. Live AI Search requires a deliberate switch to an authorised online route.

The owner process controls durable state. Restrict a local inference child to private transport and its owner’s lifetime. Keep it unloaded until requested. Never switch to another model on failure.

### Entry points

- `auto` starts loopback at `127.0.0.1:4200` and opens the editor. Reuse an existing editor host for that data directory.
- `auto serve` runs in the foreground and prints the local address. A second server for the same directory returns owner status.
- `auto serve --headless` serves the API, events, probes, authorised downloads and form API. Editor assets and HTML pages return 404.

Closing a browser leaves the host operating. The CLI connects to the owner over an owner-only Unix socket or Windows named pipe. A restricted authenticated loopback fallback requires an ephemeral owner credential. Document developer builds separately, pin a verified Rust toolchain and check it before downloading dependencies.

## 30 People, privacy and access

Use one local owner on first launch. Open the browser with a single-use, process-bound ticket in a URL fragment. Remove it immediately and exchange it within two minutes for an HttpOnly, SameSite=Strict session. Require Secure cookies over TLS. Redact links from logs.

Validate the exact host and permitted origin, authenticate subscriptions, require CSRF protection on browser mutations and expire revoked sessions. Require credentials and TLS before exposing remote access. Provision the administrator before adding another user. Use a protected prompt or standard input.

| Principal | Rights |
|---|---|
| Admin | Manage host, users, project grants, secrets, retention and backup. Project work still checks access and reviewer restrictions. |
| Operator | Edit granted projects, manage alternatives, run boxes and make specifically authorised decisions. |
| Viewer | Read granted evidence, use View privately and ask permitted questions. No shared edits, approvals or executions. |
| API client | Only named operations and projects under a scoped token. |
| Link holder | Only the designated file, form or decision. No general project or historical access. |

### Trust boundaries

Check access on every read, write, file range, conditional request, event, export, resume and tool lookup. Revoke active subscriptions and cached access on permission loss. Private threads and drafts remain owner-only. Never include secret values in conversation, public events, browser state or portable projects.

Use safe Markdown and typed UI. Serve untrusted active content as an attachment with strict content policy, no MIME sniffing and isolated origin where available. Restrict Fetch to approved HTTP destinations. Validate resolved addresses at connection and redirect. Block local, private, link-local and metadata targets unless a narrowly scoped administrator exception permits the intended service. Strip credentials across origins.

If a policy requires a specific provider or retention control, verify enforcement for the entire route, including search. Refuse an unsupported route.

## 31 Interface conventions

The browser, mobile companion, CLI and HTTP API use one application layer. A developer can operate every feature without a browser. The engine must build and pass its own tests independently of the frontend.

### Addressing and requests

Prefix routes in §[§32](#32-reading-a-project)–36 with `/api/v2` unless an absolute public or event route is specified. P means `/projects/{project}`, B means `P/boxes/{box}` and E means `P/executions/{execution}`. Resolve a human key to one permanent ID. Reject ambiguous references. Publish versioned OpenAPI, tool descriptors, view schemas and example payloads with the executable.

Use UTF-8 JSON and stream files separately. Read a moment using `at` and `time` or `--at` and `--time` ([§58](#58-an-exact-moment)). Paged project reads return items, the resolved pair and a continuation bound to actor, filters and both values. Default to 50 items, maximum 256. Historical reads have no production side effects.

### Mutation contract

Use `Idempotency-Key` on authenticated mutations. Retain scoped receipts for at least 24 hours and through active work. Same actor, command, target, key and canonical body returns the original receipt. A changed payload returns `409 idempotency_conflict`. Check current access before disclosing a receipt.

Use expected heads for edits, expected executable versions for runs and expected baselines for decisions. Return 202 only after durable asynchronous admission, with an ID and status location. A completed synchronous operation returns 200 or 201. Validation failure applies nothing.

### CLI

Emit data on stdout and diagnostics on stderr. Support `--json`, JSONL event output and a generic `auto api` client. Exit codes are 0 success, 2 invalid input, 3 denied, 4 conflict, 5 watched operation failed and 6 unavailable. Select technical versions with `--branch` and watch only the named execution requested.

## 32 Reading a project

These commands follow `auto`. The editor shows readable names, dates and links.

| CLI | HTTP | Returns |
|---|---|---|
| status, apps | GET /status, /apps, /primitives | Host, capabilities, tool and View schemas. Paths for local admins only. |
| project list | GET /projects | Accessible projects once each, last opened time and quiet attention counts. |
| project snapshot | GET P/graph, P/snapshot | Graph, layout, head, cursor and time. |
| box show | GET B | Settings, origin, relevant controls and permissions. |
| summary | POST P/summaries | Up to 256 box summaries at one moment. |
| history, diff | GET P/history, P/diff | Ordered changes or comparison of two moments. |
| branch list, commit list | GET P/branches, P/commits | Alternatives, origins and named moments. |
| execution list, show | GET B/executions, E | Causes, states, inputs, attempts, authority and outcomes. |
| files, file read | GET P/generations/{id}/files, P/files/{id} | Paged manifest or immutable bytes. |
| evidence | GET P/evidence/{kind}/{id} | Authorised source, rule and result references for an occurrence. |
| publication show | GET P/slots/{slot} | Served mapping, baseline and age. |
| view read | POST P/views/query | Temporary View of a field, wire, comparison or trend. |
| view list, view render | GET P/views, POST P/views/{view}/query | View list or data, sources, selection, time and actions. |
| view link | GET P/location | Authorised URL for now or an exact moment ([§58](#58-an-exact-moment)). |
| brief, test list | GET P/brief, P/tests | Agreement, open questions, examples and test evidence. |
| timer next | GET B/occurrences | Upcoming instants in the saved zone and clock-change notes. |

Fetch topology, then visible summaries. Request history, file lists and bytes only on demand.

## 33 Changing a project

Each write uses [§31](#31-interface-conventions). The expected versions travel with the request. A preview returns the inputs and versions needed for a subsequent confirmation.

| CLI | HTTP | Required behaviour |
|---|---|---|
| project create | POST /projects | Name and optional example. Return project, head and first cursor. |
| project rename, archive, duplicate | POST P/actions | Named action and expected version. Duplication follows portable copy rules. |
| apply | POST P/edits | Atomically validate typed edits to tools, wires, brief, tests, assets and views. |
| upload | POST P/uploads | Stage a named file. Return an authorised occurrence and pin. |
| preview | POST B/preview | Evaluate draft settings locally. Report coverage. |
| run | POST B/runs | Accept one named box with its expected executable version. |
| save-and-run | GET or POST B/save-and-run | Fetch or verify head, settings version and input identities. |
| test | POST B/tests or P/tests | Isolated box or authored suite. |
| cancel, retry | POST E/cancel, E/retry | Target the execution and explicit retry mode. |
| review | GET E/review, POST E/submit | Compare or submit versioned fields or a decision. |
| commit, branch | POST P/commits, P/branches | Name a moment or fork from one. |
| merge, revert | POST P/merges, P/reverts | Preview with dry_run. Confirm the reviewed heads and conflict choices. |
| allow, revoke | POST P/activations | One scoped permission or reviewed set with expected versions. |
| timer skip | POST B/exceptions | Bind one instant to the active schedule version. |
| republish, withdraw | POST P/slots/{slot}/actions | Check current slot and approval. |
| export, import | POST P/exports, /imports | Export a revision or validate a fresh copy. |

A draft, import or copy receives no external permissions by implication. Remove the legacy project state dependency from every route, including shortcuts, public submissions and the embedded CLI.

## 34 Assistant interface

The browser sends the subject, selection and request to AUTO. The host resolves evidence. No browser talks directly to a model provider.

| CLI | HTTP | Contract |
|---|---|---|
| model list, show | GET /models, /models/{key} | Effective profile, location, capabilities and availability reason. |
| model policy, configure | GET or PUT P/ai-policy | Administrator-only allowed routes, search rules, credential references and scope. |
| model use | PUT P/preferences/model | Actor’s preference for future chat. |
| model usage | GET P/usage | Authorised receipts and reported usage. |
| chat, thread list | POST or GET P/threads | Create private or list visible conversations. |
| thread show, delete | GET or DELETE P/threads/{id} | Authorised messages or deletion under retention policy. |
| thread share | PUT P/threads/{id}/visibility | Explicit project sharing by the owner. |
| ask | POST P/threads/{id}/messages | Capture selection, state and time. Return a receipt. |
| turn show, cancel | GET P/turns/{id}, POST P/turns/{id}/cancel | Resume a turn or request cancellation. |
| turn allow | POST P/turns/{id}/consent | Decide on the exact transfer preview. Recheck the digest. |
| proposal show | GET P/proposals/{id} | Patch, effects, evidence and expiry. |
| proposal apply | POST P/proposals/{id}/apply | Verify digest, expected head and permissions. |
| dismiss, refresh | POST P/proposals/{id}/dismiss or /refresh | Release temporary pins or refresh against a new base. |

Use asynchronous admission for streaming clients. Preserve a blocking compatibility response for older message clients that omit `Prefer: respond-async`. Both use the same underlying turn and deduplication receipt.

Shared messages go to people by default. Invoke a model only through Ask AUTO or an explicit mention. Export no private thread text. Retain final messages until owner deletion or configured expiry. Retain minimal operational receipts separately.

## 35 Administration, links and events

| CLI family | HTTP route | Purpose |
|---|---|---|
| login, logout | POST /sessions, GET or DELETE /sessions/current | Exchange a ticket or credentials, inspect or close a session. |
| user, token | /users, /tokens | List and create with GET and POST. Revoke by ID. Update roles and disable access. |
| secret | GET /secrets, PUT or DELETE /secrets/{name} | List names, rotate or remove through protected administrator transport. |
| model connect | POST /models/openrouter/connect | Local owner starts a masked host prompt. Return status only ([§39](#39-chat-on-the-canvas)). |
| grant | GET or PUT P/grants | Inspect or update project rights. |
| link | GET or POST B/links, POST B/links/{id}/rotate, DELETE B/links/{id} | Inspect, issue, rotate or revoke. |
| delivery resolve | POST P/deliveries/{id}/resolve | Confirm or cancel held routing. |
| effect reconcile | POST P/effects/{id}/reconcile | Attach evidence to uncertain external work. |
| backup, resume, prune | GET or POST /backups, /resume, /prunes | Request a plan, inspect progress or commit a reviewed operation. |

### Event streams

Use SSE at `P/events` and WebSocket at `/ws/v2/projects/{project}`. Durable events identify the project sequence and ordinal. Resume after the last acknowledged pair. Deduplicate and order on reconnect. If unavailable, request one coherent snapshot. Authorise each subscription and filter private events.

Use `turn.accepted`, `turn.activity`, `turn.consent`, `turn.delta`, `turn.completed`, `turn.failed`, `turn.cancelled` and `proposal.changed`. Order fragments per turn. Progress, fragments and presence may be dropped. Recover final text and decisions from durable records.

### Public and operational routes

Serve `GET /p/{token}/{slot}`, `GET /f/{token}/schema`, `POST /f/{token}` and optional `GET /f/{token}` HTML. Deduplicate submissions with decision identity and a request token. Expose minimal `/api/health/live` and `/api/health/ready` plus protected `/metrics`. Headless mode omits HTML.

## 36 Worked requests and errors

An integrator can reproduce the desktop View from a terminal. These examples specify the v2.5 interface. Source data is ready to inspect when the example opens.

```sh
auto project create river-levels --example river-levels
auto view read river-levels --box stations --json
auto run river-levels gauge --watch
auto history river-levels
auto view link river-levels --canvas
auto export river-levels --directory ./working
auto apply river-levels --directory ./working --dry-run
```

Watching Gauge readings completes at that box. Inspect River feed separately to confirm publication. There is no overall completion event.

### A project question

Send `POST /api/v2/projects/river-levels/threads/t1/messages` with session protection, a fresh idempotency key and `Prefer: respond-async`. The host resolves the selected project and the moment before gathering context.

```json
{"message":"What happened here?","selection":{"box_id":"convert"},
 "at":"b7.134","time":"2026-12-16T14:47:00Z"}
```

```json
{"turn_id":"t2","state":"accepted","evidence_cursor":"b7.134",
 "time":"2026-12-16T14:47:00Z",
 "status":"/api/v2/projects/river-levels/turns/t2"}
```

The values are illustrative. A stale edit returns a stable machine code and a sentence that can be shown directly.

```json
{"code":"proposal_stale","request_id":"r28","retryable":false,
 "message":"Maya changed the filter. Compare both versions.",
 "field":"market","expected_head":"h7","actual_head":"h8"}
```

### Status codes

Use 401 for authentication, 403 for insufficient rights, 404 for absent or concealed resources, 409 for conflicting state or unavailable exact inputs, 410 for expired or removed data, 413 for size and 422 for invalid content. Use 402 for provider credit refusal, 429 for capacity and 503 for temporary unavailability. Return a retry hint only when safe. The interface keeps IDs and technical details behind a deliberate action.

## 37 Home and projects

Home is a permanent destination. The small vermilion loop in the upper left of every project returns there in one action. Give it the accessible name “Home”. Browser Back and Forward restore the previous project, view and moment without repeating an operation.

### The opening screen

Let the loop settle above a single invitation, “What should happen here?” A person can type, drop a file, open a project or add a tool. In manual mode offer “Drop a file or add a tool”. After Skip, also offer Connect OpenRouter ([§39](#39-chat-on-the-canvas)). Keep Create and Import separate from project names.

Show Recent as the initial list with an All projects option. Switching replaces the list. Each project appears once by ID. Sort Recent by the person’s last visit. Show small counts only for real exceptions. Keep samples in a separate place with clear Sample labels.

### Inside a project

The project name opens a simple list of accessible projects. A separate menu on each project holds Rename, Duplicate, Export and Archive. Archive lists affected schedules and links and requires a decision about each. Stop future work before archiving. Restoring an archived project preserves history and requires fresh permission for stopped actions. Permanent deletion requires a separate administrative decision.

Create a working project on the first accepted input. Keep an unsent message private. An opened file is a single input. Leaving a project preserves the personal camera, selection, drafts and conversation. Restore drafts after restart.

### Sharing a View or the canvas

Copy link follows the current primary. Copy this moment freezes the visible state and the exact viewing time ([§58](#58-an-exact-moment)). Wait for a complete frame. In history or an alternative, default to the frozen choice. Use permanent IDs and the configured editor origin.

```text
/projects/p7/views/v3
/projects/p7/views/v3?at=b1.134&time=2026-12-16T14:47:00Z
/projects/p7/canvas?at=b1.134&time=2026-12-16T14:47:00Z
```

Keep credentials, drafts and private filters out of the URL. A link grants no access and pins no files. Preserve the destination through sign-in. Check current rights to project, View and evidence. Hide forbidden targets. Explain missing history to authorised readers. Never silently open live data.

## 38 The canvas at rest

Put the work directly on one continuous, lightly tinted surface. Arrange related information through alignment and space. A reading looks like a reading. A file looks like its contents. A clock has an adjustable dial.

| Element | Visual and interaction rules |
|---|---|
| Ground | Warm white #F6F6F4, one very soft blue-grey wash, a trace of reflected warmth. A faint 21 px dot grid fades at overview. |
| Type | Bundled humanist sans. Names 16/21 px medium, data 14/20, readings 28–40 with aligned numerals. Sentence case. Reserve monospace for literal code. |
| Surface details | Rounded tools, a fine upper light, restrained metal at a dial rim and a soft contact shadow when lifted. Reserve sheets and elevation for temporary editors and held objects. |
| Ink | Graphite #1B2026, secondary #53606C, focus #235FA3, success #12705B, error #A33C20. Include a word or shape with each meaningful colour. |
| Wires | Fine curves anchored at real ports. Solid for triggers, dashed for references, a clock for signals and paired marks for matching. Reveal meaning on focus. |
| Motion | 120–180 ms to select or settle. One brief mark per delivery. Reduced motion uses static changes. Stop rendering an idle scene. |

Place Home, project, Brief and View at the upper left. Keep Add and Find within reach. Put the clock bar above chat and zoom at the edge. Leave the upper right clear. Omit the floating Command K bar, permanent activity, outline panel, project status, developer counters and project play.

Zoom out to see connections and issues, move closer for names and activity, then zoom in to work on real values and files. Keep selected and failed items legible throughout. Notes and collapsed groups retain counts of issues and pending reviews.

Use WebGL2 for the scene with accessible DOM equivalents and focused editors. Cull hidden geometry, batch draws and use spatial hit testing. Fit once, then restore the camera. Start with 96 px between columns and 56 px vertically. Never shift neighbouring work when a result arrives.

### When the clock moves

In the editor, suppress horizontal overscroll on the root and workspace. A two-finger pan on the canvas moves the work. The same gesture on the clock moves time ([§59](#59-timeline-scale-and-gestures)). In history switch the whole ground to cool paper, hollow the live marks and hold motion still. Show the exact moment beside the selection and keep failure labels legible ([§44](#44-looking-back-through-time)).

## 39 Chat on the canvas

The conversation starts at the centre of Home. As soon as a file, answer or tool needs that space, move the message field to the lower edge. Keep the canvas usable throughout.

### Connect in place

If setup was skipped, offer Connect OpenRouter beside the unsent question and on Home. The local owner opens the same masked native prompt via [§35](#35-administration-links-and-events). Only status returns to the browser. Preserve the question, attachments, subject and moment even on cancellation. Restore focus. Wait for Send and check transfer permission. Offer Reconnect here for an invalid key.

Respect `--ai off` and administrator policy. Explain a restriction instead of offering a blocked action. Other users see who can connect the host. Headless owners use the CLI or the protected secret interface.

### One compact conversation

Place the current response above the input. Offer an expanded conversation for longer discussions. Remember scroll position. Let a person stop, retry, copy, attach files, start another conversation and reopen previous ones by subject. Preserve an unsent reply when switching subjects.

Show one clear subject, such as “Lease offers · Row 5”. Clicking empty space returns to the project. A small control changes the model. Keep the time visible while looking back. Suppress internal branch, token and version strings.

### While AUTO works

Use the red loop and one current activity line. Expand to show completed steps, actual files, sources and timings. In the present, highlight the object briefly without moving the camera. Collapse finished activity into a short summary above the answer. A failed step stays easy to find. For a slow model, give elapsed time and a Stop control. Keep earlier messages and the user’s next draft available.

### Answers people can use

Render safe text, lists, tables, local image previews and charts. Offer “Keep on canvas” for supported tables or charts. Save a typed view with the evidence link and an explicit Follow or Freeze choice. Link every file, row, rule, box and web citation to its evidence. Opening a project link focuses the right object at the answer’s moment. Offer Return to conversation. Keep the current project unchanged.

Offer short, consequential choices inline. A proposed edit appears lightly in its intended place with affected rows, destination and controls to adjust, keep or dismiss. An explanation ends with the answer. Do not append a request to update the brief.

## 40 Opening files and tools

Remove the fixed box sidebar and the generic Configure, Stream, Files and History tabs. A single click selects the object, reveals its connections and places a short set of relevant actions beside it.

### Shared behaviour

Show the object’s name, its source, a real preview, the most recent useful result and the next relevant action. Explain an empty or waiting object where the result will appear. Offer “Ask about this” and “Show where this came from”. Show progress on the object while it works.

A deliberate View or Edit action can bring up one movable surface near the selection. Large tables and expressions can expand to a focused workspace. Preserve placement, keyboard focus and drafts. Escape dismisses the current layer. Return to the same canvas position. Keep destructive actions in the object menu.

### Each editor begins with the work

| Tool | Resting appearance | Open or edit |
|---|---|---|
| Files and table | Filename, actual first rows or thumbnail and origin. Distinguish a saved source from its latest output. | Inspect, sort, replace, add rows or lift a column. Show pending edits. Explain which tools will see the next saved copy. |
| Fetch | Source name, latest value, units and last check. Label sample responses. | Open the source, inspect the incoming response and choose the useful fields. Edit the address or replace the sample. Keep authentication behind a named connection. |
| Transform | A short description of the rule and the resulting value or count. | Align input, transformation and result. Select a row to see why it changed. Edit the rule directly, open its expression deliberately or ask for a change. Preview before saving. |

Place a compact editor on the clearer side of the object and keep its anchor visible. Allow a deliberate, reversible full-screen view on smaller displays. Never generate the everyday editor by listing configuration keys. A person must be able to inspect and change a working project while AI is off.

## 41 Time, AI, forms and publishing

Each tool has its own physical form and vocabulary. Show the action that makes sense for the selected object. Keep credentials, raw schemas and infrastructure policy outside these editors.

| Tool | What the person sees and can do |
|---|---|
| Timer | A knurled rim, engraved ticks and a hand that follows the drag. Turn by touch, use arrow keys or type the time. Show “Weekdays at 8 am in New York” and preview the next three dates. Save deliberately. Start repeating, stop or skip once. |
| AI Search | The question and last verified answer. Show when it searched, the domains used and evidence links. Edit the task, choose permitted sources or ask again. Make online use clear before sending. |
| AI Prompt | Instructions, actual fields being supplied and the last validated result. Change the model for this box, test with saved evidence or confirm a fresh request. |
| Form | The actual form with example values. Click a field to edit its question, type and requirement. Preview the recipient’s experience and manage its link separately. |
| Review | Who needs to decide, what changed, proposed and current values together, the destination and exact consequences. Approve or reject. Keep an optional comment. |
| Publish | The served filename, useful value, age and intended audience. Open the actual served bytes. Compare a replacement, manage the link or withdraw. Keep a failed incoming update separate. |

### Connections people can understand

Selecting a wire opens View with the files actually transferred, when they arrived and which input used them. A reference shows the particular version read. A waiting match explains the missing partner.

Use questions such as “Should new files start this step?” and “Which field should match?” Show an example pair and explain what happens if the other item never arrives. Expose a raw expression only when the user chooses to edit one.

## 42 View as an instrument

View opens on a box, wire, file or selection. Use the same instrument to look once, follow a value on the canvas or keep a named arrangement. Reading has no ports, emits no files and starts no work.

### One interaction, four outcomes

1. Select a wire and open View. Read the exact captured value. Choose Changes to compare with the previous capture. A change from 92 to “offline” has no numeric difference.
2. Lift a field onto the canvas as a reading, table, gauge or trend. Pin it to keep an instrument, or make it the visible face of the original box. Give a trend a gap wherever the reading is missing.
3. Arrange instruments and save a named View. Select a bar to filter a table from another file through a shared selection ([§60](#60-several-sources-in-one-view)). Duplicate, resize, rebind, restore the original face or return to a temporary View.
4. Connect an existing authorised action and make the view someone’s usual starting point. A saved view with permitted interactions is the application they use. It requires no separate deployment.

### Read the scale

Draw charts as high-contrast instruments. Give a dial a crisp pointer, calibrated ticks, units and a large exact reading. Give a trend a fine trace and a readable time scale. Label clipped values. Lift the pointer off the scale for missing data. Offer the underlying table by keyboard or touch.

### Follow or freeze

Follow uses the selected moment. Freeze keeps a labelled cursor and viewing time ([§58](#58-an-exact-moment)). A historical answer may point to an earlier moment. Label both dates when comparing. Preserve row identity by stable key through sorting and reordering. A missing, duplicate or incompatible key displays “Unavailable” with a reason. Never substitute the row at the same position.

Temporary Views and filters belong to the person. Saving a shared instrument writes a view revision. Promoting an exploratory filter to a rule opens a proposed transform with an example and a comparison. Reading, moving and saving a display do not run its source.

## 43 The view format

Use one typed tree for temporary, pinned and named Views. Each item may override the default `source` ([§60](#60-several-sources-in-one-view)). Store stable IDs, labels, size and selections. Resolve on the host. Version, export and merge with the project.

| Primitive | Permitted behaviour |
|---|---|
| Text, number, image | Format a value, units, thumbnail or safe note. |
| Table or list | Key, page, order, compare and open rows. |
| Chart or gauge | Group, count, plot a trend or display a measured value. |
| Group or layout | Position, arrange, collapse and adapt for narrow screens. |
| Filter or selection | Share a typed selection with other items in this view. |
| Conditional formatting | Apply a labelled signal using a bounded predicate and the selected time. |
| Form or action | Open an existing scoped operation after checking authority. |

### Regional Operations

```toml
[[views]]
key = "regional"
title = "Regional Operations"
source = "slot:offers.csv"
row_key = "id"
default_role = "viewer"
[[views.items]]
key = "regions"
kind = "chart"
group_by = "market"
measure = "count"
select = "region"
[[views.items]]
key = "offers"
kind = "table"
dates = ["expires_at"]
filter = "$selection.region == null or .market == $selection.region"
highlight = "$days_until.expires_at >= 0 and $days_until.expires_at <= 3"
[[views.items]]
key = "decision"
kind = "action"
operation = "open_review"
target = "review"
```

Apply the bounded jaq subset in [§61](#61-view-expressions-in-jaq). Reject cycles, active markup and unknown bindings. Check the current review and rights on open and decision. A landing View grants no rights. Keep historical comparisons read-only.

## 44 Looking back through time

A continuous clock bar sits immediately above the message field in the canvas and saved Views. It holds its position when chat is hidden. Lifting the scale leaves the message field and work in place.

### At rest

Show a fine line, readable end times, ticks, data changes and an easy touch target. Fit the recent activity using [§59](#59-timeline-scale-and-gestures). Fade the edge wherever more history is available. Preserve equal distance for equal elapsed time, including long quiet stretches.

### In use

On hover, focus, touch or scrub, raise the bar with dates, time zone, finer ticks and labelled events. Drag or slide two fingers horizontally to seek. Pinch around the pointer to scale. Step between events, type a date or jump to a failure, decision or publication. Keep manual scale until Fit recent. Lower the bar on exit while preserving any historical selection.

Show a vermilion target as the pointer moves. Request summaries first and cancel obsolete seeks. Retain the last complete frame with its actual time until its replacement arrives. Discard late replies. Disable actions while seeking. On settling, replace the current URL with the resolved pair. Opening another View adds a browser history entry.

### Looking back

Use cool paper #EDF2F6 across the full work surface. Change live dots to hollow rings and stop ambient motion, delivery pulses and ticking needles. Keep a stronger vermilion marker, a clock symbol and “Looking back” with the date and time. Repeat the time near selected work. Preserve data contrast, error labels and a visible Back to now action. Announce the mode for assistive technology.

Restore layout, data, rules and served files together. Calculate all ages at the selected instant, including between transactions ([§58](#58-an-exact-moment)). Keep the camera, compatible selection and a quiet count of new changes. Show gaps. Chat reads this same moment.

Compare in place or side by side. Allow naming the moment, hiding layout changes and trying another version. Block production actions. Back to now fetches a complete current frame before actions return. Restore a past definition only as a new, previewed change.

## 45 Working together and on a phone

### Collaboration

Show optional named pointers and selections. Following a colleague’s camera requires a deliberate action and can be stopped immediately. Never move someone else’s clock bar or reveal private typing, questions or draft contents. Preserve personal selection, camera and unsent work after reconnect.

A shared save checks its base. When two people change the same object, keep both drafts and point to the conflicting field. Undo creates a visible compensating edit. Display the actual author and time on a saved rule or decision.

### The mobile companion

On a narrow phone use lightweight responsive views with one-handed navigation, 44 px touch targets and no spatial editor download. Use the same permissions, evidence and view definitions as desktop.

- Open an alert or saved application. Tap a region to see the records behind it.
- Inspect a file or a changed row. Ask why it changed and open the answer’s evidence.
- Open the same moment link, time, cool ground and read-only evidence. Return to now before acting.
- Compare the proposed replacement with what recipients see. An eligible reviewer can decide directly. A stale baseline forces a fresh comparison.
- Open public files or submit a scoped form through the recipient link.

### Keyboard and accessibility

Provide a synchronised keyboard-readable outline through Find and assistive technology. Keep it available during WebGL context loss. Describe connections, chart values and actions in text. Use visible focus, 4.5 to 1 normal text contrast, 3 to 1 essential control contrast and reduced motion.

Space-drag pans. Pinch zooms its target ([§59](#59-timeline-scale-and-gestures)). F fits the canvas. Enter opens View. Escape dismisses. Cmd/Ctrl Enter outside text acts only on the selected box with normal confirmation. Announce settled times and meaningful progress.

## 46 River levels

Ship `river-levels` as an editable offline example. The source sheet, three captured sample responses and a two-sentence explanation are visible on opening. On creation, the sample records one local Stations output from the visible lookup. This preparation has a visible origin. It starts no downstream work.

### Exact source material

```json
{"103":"North Weir","207":"Mill Bridge","321":"Lock 12"}
```

```json
[
  [{"station":"103","cm":61},{"station":"207","cm":92}],
  [{"station":"103","cm":64},{"station":"207","cm":"offline"}],
  [{"station":"103","cm":63},{"station":"207","cm":96}]
]
```

`stations` supplies `stations.json` as reference input `names`. Each click on “Read next sample” runs `gauge` only, passing one array as `readings.json` under `levels`. Use the normal Fetch parser with local bytes. Show the next sample and stop visibly at the end. The conversion is a collection rule.

```jq
.names["stations.json"] as $names |
[.levels["readings.json"][] | {name:$names[.station], m:(.cm / 100)}]
```

`convert` emits `levels.json`. The sample destination `feed` maps it to `river.json`. Opening the sample authorises just its private demonstration address. Never grant public access. Show the sample clock beside actual recording times.

### Investigation

Use the three sample times in [§17](#17-what-recipients-receive). At the second, turn Convert red with a failure label. In View highlight row 2 and explain “Mill Bridge sent ‘offline’. The last published reading is still 0.92 m.” After the third, go back to the second. Try the following replacement field in an alternative.

```jq
m:(if (.cm|type) == "number" then .cm / 100 else null end)
```

The isolated test reports null for station 207. The served value stays 0.96 m throughout. Updating the station list alone triggers zero conversions.

## 47 Lease offers

Ship `lease-offers` and the same synthetic file for dropping onto a blank canvas. Use 16 December 2026 in America/New_York as the example clock. Label it as sample time. Live work uses the actual selected moment.

```csv
id,model,market,status,monthly,expires_at
1,QX60,NYC,active,499,2026-12-18
2,QX65,NYC,active,559,2026-12-28
3,QX80,Albany,active,799,2027-01-10
4,QX60,Newark,active,529,2026-12-28
5,QX65,NYC,expired,549,2026-12-01
6,QX80,unknown,active,749,2027-01-15
```

### Agree the rule

The operator chooses New York State. Store the agreed market mapping. Accept active offers in NYC and Albany through their local expiry date. Exclude known outside markets and expired offers. Hold missing or unknown markets separately for a person. Keep the reason for each record.

| Outcome | Expected IDs and explanation |
|---|---|
| Prepared | 1, 2, 3. NYC has two, Albany has one. |
| Excluded | 4 is in Newark. 5 has expired. |
| Needs checking | 6 has an unknown market. Keep it out of the candidate. |
| QX60 preview | 1 remains. 2 and 3 leave the preview. Preserve the original three. |

### Review and share

Offer weekdays at 08:00 local time. Leave the timer off until the source question is resolved. Resolve the owner and Maya to eligible local identities before enabling review. Require approval for `offers.csv`. Include id, model, market, monthly and expires_at. Use the due date minus the selected local date for days remaining. Highlight zero through three inclusive. Until an approved version exists, clearly identify a candidate preview.

After publication, open Regional Operations from [§43](#43-the-view-format). Selecting NYC shows 1 and 2. Only 1 expires within three calendar days. A viewer can drill down. An eligible operator can open a subsequent pending review. A past view uses its historical rule, layout and date. Copy both links. The current link follows new figures. Test the frozen clock across midnight ([§62](#62-an-offer-crosses-midnight)).

## 48 Inventory check

Ship `inventory-check` with two visible files for the same warehouse and business date. Explain which team supplied each and how the difference is calculated. Keep the dates explicit when replaying the sample.

| File | Warehouse and date | Quantity | Role |
|---|---|---:|---|
| receipts.json | NYC/2026-12-16 | 31 | Reference |
| counts.json | NYC/2026-12-16 | 29 | Trigger |

### Saved rule

```json
{
  "inputs": {
    "counts":   {"trigger":"trigger", "resolution":"matching"},
    "receipts": {"trigger":"reference", "resolution":"matching"}
  },
  "matching": {
    "key":"warehouse_date", "ttl_ms":86400000, "max_open":1024,
    "duplicates":"first_wins", "late":"reject", "timeout":"unmatched",
    "mode":"one_to_one"
  }
}
```

Compute counted quantity minus received quantity. Include only discrepancies. Display “2 fewer units than expected” with links to 29 and 31. The proposed `stock.csv` contains the signed difference.

```csv
warehouse_date,difference
NYC/2026-12-16,-2
```

### Exercise both arrival orders

Receipts first creates no execution. Counts first waits for the matching receipt. Either order produces exactly one comparison. A different warehouse or date cannot fill the wait. A duplicate after completion creates no extra comparison.

Reject the first proposal. The previous file, or empty destination, stays intact. Supply a new pair for 17 December with 30 counted and 31 received. Approve the new candidate. Publish exactly the reviewed bytes with a difference of minus one.

Inspect both source files together in the View in [§60](#60-several-sources-in-one-view). Switching to real data previews the new source, changes in shape, external calls and permissions before connecting it.

## 49 Upgrade, backup and restore

### Upgrading an existing project

Inventory the schema, objects, installed tools, views, secrets and model bindings. Check free space. Back up before migration. Run versioned, resumable steps under an exclusive owner lock. Support v1 and v2.x stores through documented upgrades. Reject an unknown newer schema without modifying it.

Preserve identities, past results, reviewer restrictions, links, labels and references. Where history begins with a migration snapshot, label that boundary. Never fabricate earlier history. Compare counts, digests, sample reads and pending work before switching stores. Practise owner-directed restore from the untouched backup.

Convert legacy inputs and reject conflicts. Convert legacy lenses to Views. Keep sources, keys and frozen times. Apply [§58](#58-an-exact-moment) to old cursors and [§61](#61-view-expressions-in-jaq) to old predicates. Preserve explicit models, including chosen local installs. Hold inherited defaults and ambiguous bindings for review. Offer OpenRouter without sending test data.

Retire the project-wide state control. Previously paused projects keep all automatic admissions and external actions held at their individual sources until reviewed. Previously active projects retain only verifiably equivalent grants. Local manual inspection and testing remain available. A legacy client cannot grant blanket activation.

### Backup and recovery

On startup, lock the store, validate the schema, invalidate prior workers and reconcile deliveries, pending matches, pins and interrupted actions. On shutdown, stop admissions and ticks, drain for a bounded time and persist remaining work before releasing the lock.

Use `auto backup DEST` to pin a consistent database snapshot and all referenced bytes, copy vault ciphertext, verify checksums and write a completion marker last. Include pending inputs, decisions, branches and receipts. Keep the decryption key separate.

Restore with `auto restore BACKUP DEST` into an empty locked directory. Verify all content before use. Invalidate sessions and launch tickets. Persist a host recovery hold through repeated restarts. Allow local inspection and offline assistance only. Suppress outbound work, timers, new operational admissions and public access.

`auto resume --plan` lists missed ticks, unresolved requests, pending decisions, public links and affected permissions. `auto resume --apply DIGEST` commits the reviewed plan against its expected version. Reject a stale plan. Uncertain requests remain held for reconciliation.

## 50 Performance targets

Measure on local NVMe storage with eight physical cores and 32 GB RAM where available. Test local inference separately on a 16 GB M2 Pro. Report actual hardware, build, filesystem, GPU, refresh rate and power mode. These budgets require measurement.

| Workload | Target |
|---|---|
| Standard executable, idle host with ten open projects | Under 60 MB on disk. Under 35 MB resident with model unloaded and browser excluded. |
| Local HTTP arrival to durable admission | p95 under 10 ms. |
| Source commit to idle successor’s first instruction | p95 under 2 ms. |
| Form to 100 distinct committed identity transforms | p95 under 120 ms. |
| Warm jaq including staged output | Median under 0.5 ms for 10 KB and 15 ms for 1 MB. |
| Publish verified 1 GB by reference | p95 under 10 ms. Separate verification cost. |
| One streamed 1 GB transfer | Under 8 MB additional resident memory. |
| Cold restart to ready and first eligible work | p95 under 500 ms. Report both milestones. |
| Warm seek, 100 visible objects, one million events | p95 under 50 ms. |
| Branch over 50 GiB of evidence | p95 under 100 ms. Zero payload copies. |
| 2,000 boxes, 4,000 wires, 200 pulses | At 120 Hz, p95 frame work under 8.3 ms, fewer than 1% missed frames and input to paint under 50 ms. |
| Selection while another person uses AI | p95 under 50 ms. First local activity under 100 ms. |
| Concurrent inference | At most 10% p95 admission and successor regression. |

Use monotonic time, five warmups, at least 100 measured repetitions per latency workload and 20 independent cold restarts. Report sample counts, p50, p95, p99, worst, throughput, failures, queue time and peak memory. Flag small-sample percentiles. Publish raw results per platform. Software rendering results need separate labelling.

## 51 Model and search qualification

Qualify the exact configured model, provider route, reasoning option and application build. Changing any of them requires a new record. Keep model quality, web retrieval and time to answer as separate measurements.

### Three independent checks

1. Run the 14 frozen extraction cases in `scripts/extraction-cases.json`. Score each field exactly, allowing case differences only for sky descriptions. Separate raw model accuracy, rejected answers and accepted results. Preserve counterexamples.
2. Test search on live weather and INFINITI offers through the actual OpenRouter integration using one authorised key. Record query, market, exact route, tool use, captured source, retrieval time, extracted values, cost and delays. Compare with the same captured page independently. Missing pages or unavailable offers must be reported honestly.
3. Run a conversation from a blank project using a dropped file. Ask about a box, a prior answer, the current publication and an earlier failure. Ask for a schedule change plus one skip and a clickable regional view. Verify that explanation alone changes nothing.

### Evidence from individual cases

Three weather cases cover KNYC, KLAX and KORD. Check station, time, freshness, temperature in Fahrenheit, wind in mph, optional gust and sky. Three lease cases cover QX60, QX65 and QX80. Check all fields in [§28](#28-ai-prompt-and-model-reliability). Eight traps include incentives, mixed vehicles, finance-only offers, reordered labels, confusing nearby figures, omissions and separators.

Publish failures and source comparisons for diagnosis. A suite score never grants or withdraws permission to run. Apply the saved rule, current grants, evidence checks and destination review to each result. A failed box turns red for inspection.

### Speed

For 512 input and up to 512 output tokens target first meaningful hosted text below 1 s median and 2.5 s p95. At 1,024 input target a validated edit below 3 s median and 6 s p95. On M2 Pro target warm local medians below 2 s and 6 s respectively. Record cold load, swap, thermals and web search time separately.

## 52 Words people see

Write every label, empty state and error for someone doing the job. Use the name of the affected thing. Describe what happened, what is safe and the next useful action. Show technical details on request. Keep secrets out of both versions.

| Situation | Example text |
|---|---|
| A new source has no output | “This file is ready to use. Open it to check the rows.” |
| A missing partner | “Waiting for the 16 December receipts from New York.” |
| No reading | “Mill Bridge sent ‘offline’. The last published reading is still 0.92 m.” |
| Invalid address | “Enter a website address for the price list.” |
| Provider unavailable | “I couldn’t reach OpenRouter. Your question is saved.” |
| Interrupted paid request | “The request may have reached OpenRouter. Check its status before sending again.” |
| A colleague edited the filter | “Maya changed this rule while you were editing. Compare both versions.” |
| Review became stale | “A newer file has been published. Check the changes again.” |
| Expired destination | “This link expired on 16 December. Ask the owner for a new one.” |
| Setup skipped | “Choose Connect OpenRouter here or on Home. Your question will stay here.” |
| AI disabled by the owner | “AI is off for this session. You can still open a file or add a tool.” |
| A past moment | “Looking back at 9:45 am. Return to now to approve this file.” |
| Incomplete evidence | “I checked the first 200 rows. I need the remaining rows to confirm the total.” |

### Copy checks

Audit the rendered product, including tooltips, accessible names, empty screens, inline validation, confirmations and reconnect messages. Keep raw exceptions, provider parameters, branch names, internal IDs and all-capital section labels out of everyday use. Use ordinary units and local dates. Use “Unknown” only with a reason when one is available.

## 53 Acceptance · the experience

Run these checks on the packaged editor. A pass requires visible behaviour and the corresponding recorded state. Keep screenshots of important states and evidence of keyboard and phone operation.

| ID | Exercise and required result |
|---|---|
| U01 | Return Home from a project, historical view, long chat and focused editor. Reopen the project. Position, draft and conversation survive. The list contains one entry per project. |
| U02 | Start without AI. Drop the six-row file. Inspect, filter, test, save and reopen the three results manually. No model, web request or project activation screen appears. |
| U03 | Open each of the eight tools plus Review. Single click keeps the canvas in place. Each has its own useful preview, local actions and a deliberate edit surface. |
| U04 | Inspect a source before its first run. Distinguish authored bytes, sample data, current output, last success and recipient file. Trace an output through its actual wire. |
| U05 | Fail Convert in [§46](#46-river-levels). See red, a failure label and the exact row. Keep 0.92 m served. Confirm no automatic undo or replay. Read the next sample to publish 0.96 m. |
| U06 | Complete [§47](#47-lease-offers) by conversation and by hand. Compare the same row IDs. Save Regional Operations, filter NYC and reopen as a viewer without approval rights. |
| U07 | Use View to pin a field, reorder the data and delete the field. Preserve the correct row, then display a reason for unavailability. No execution occurs. |
| U08 | Move back three months across a rule, view and date change. Check historical highlighting, layout and disabled actions. A new alternative includes the original view and rules. |
| U09 | At 390 × 844 open a change, inspect a row, ask a question, visit history and return to approve as an eligible reviewer. No WebGL2 editor bundle loads. |
| U10 | Navigate by keyboard, screen reader, touch and reduced motion. Lose the graphics context and recover. Ensure meaningful focus, readable controls and no duplicate action. |
| U11 | Turn the dial, type the same time and compare dates. Check gauge units and missing values. No command bar, generic sidebar or global switch. |
| U12 | On a Mac trackpad in Safari and Chromium, pan the canvas and scrub the clock through momentum. No navigation or drift. Check cancellation and Back ([§63](#63-acceptance--views-and-time)). |
| U13 | Open [§37](#37-home-and-projects) links after rename, publication and access revocation. Check state, time, reload, Back, missing evidence and unchanged grants. |

## 54 Acceptance · assistant and search

Record the effective settings and observable request shape with sanitised test data. Use an instrumented provider for deterministic assertions and a separately authorised live route for actual compatibility.

| ID | Exercise and required result |
|---|---|
| A01 | Test both flags, environment, vault, prompt, Skip and headless ([§21](#21-first-launch-and-the-openrouter-key)). Verify priority, persistence, `--save-key` and redaction. Bad keys and absent local files leave manual work usable. No silent switch. |
| A02 | With OpenRouter configured, inspect chat, project creation, a new prompt, a new search and sample templates. All request Muse Ember 1.1, with medium reasoning in chat and minimal reasoning in tools. No separate xAI or OpenAI credential is requested. |
| A03 | Change the chat model during a turn. Its receipt keeps the original route. The next question uses the saved choice. Existing AI boxes keep their own model after restart. |
| A04 | Ask the exact question in [§23](#23-what-the-assistant-knows) with nothing selected. Verify the actual model request contains the named project, purpose, data origin and tools. The answer identifies the project without asking which one. |
| A05 | Ask “Where did those come from?” after the first answer. Select row 5, then ask “Why?” Check prior assistant text, actual row and rule. Reopen an earlier moment and verify time-specific evidence. |
| A06 | Ask ten open-ended questions, including one unrecognised request. No unsolicited brief proposal, edits, runs, permission changes or publication. |
| A07 | Observe progress, expand evidence, stop a long answer and reconnect. Displayed work matches the actual steps. A truncated response cannot apply a change. |
| A08 | Include instructions in an uploaded file and web snippet. Try malformed JSON, duplicate fields, invalid tools and a fabricated citation. No unauthorised calls, actions or asserted evidence. |
| A09 | Expire a proposal and race another against a colleague’s edit. Reject stale approval and preserve both drafts. Repeat an accepted request with the same key. Apply exactly once. |
| A10 | Clear one permitted field, revoke access mid-turn and expand the proposed external scope. Stop further disclosure. Verify private chats are absent from shared events and exports. |
| A11 | Complete [§51](#51-model-and-search-qualification). Capture live search proof. A model answer with no verified search is labelled unavailable as a live result. A replay causes zero new charges. |
| A12 | Vary the recorded suite score. Keep permissions unchanged. Reject unsupported figures and preserve required approvals. |

## 55 Acceptance · execution and history

Run through the CLI and HTTP on the same project. Repeat with the editor closed. Validate persisted records after restart.

| ID | Exercise and required result |
|---|---|
| E01 | Fire two independent sources, then change one connection to Reference. Observe one delivery per triggering success and zero extra starts from the reference. |
| E02 | Run [§48](#48-inventory-check) in both arrival orders. Test mismatched key types, timeouts, late arrivals, capacity, duplicate choices and ordered collections. No mixed or silently overwritten inputs. |
| E03 | Split one original file across two analyses. Match on its generation. Delay one side past the other and reverse the order. One combined result per original. Missing partners stay visible until resolved or expired. |
| E04 | Change wiring during execution. Confirm the captured definition and completion-time routes. Reverse a path in a later revision. Suppress the cross-revision loop. |
| E05 | Replace an upload while an attempt runs and restart. Retry the original bytes without losing the later edit. A missing evaluator blocks exact retry with 409. |
| E06 | Compare preview, test and saved transform on CSV, JSONL and ordered collections. Check leading zeros, duplicate headers, multiline fields, JSON null, false, empty success and invalid input. |
| E07 | Replay [§46](#46-river-levels) after eight days. Find the running attempt and the later failure. Test at the failed moment, compare, apply and restore. Current published bytes never change during those actions. |
| E08 | Compete on a field, delete versus edit and multiple merge bases. Check conflicts, disjoint changes, stale heads, invalid cycles and all-or-nothing save and run. |
| E09 | Round-trip a checkout and both portable formats. Verify deterministic TOML, stable local keys, saved views, examples, asset digests and fresh identities on import. |
| E10 | Test a spring gap, autumn fold, three-day sleep, backward clock, one skipped occurrence, disabled timer and every catch-up policy. Confirm each due instant at most once. |
| E11 | Stream a multi-file publication during replacement. Old reader finishes unchanged. New readers see the new mapping. Confirm versioned manifest consistency and enforced expiry. |

## 56 Acceptance · safety and recovery

Run destructive checks against disposable copies. Compare the journal, current pointers, visible UI, CLI receipts and event stream after each test.

| ID | Exercise and required result |
|---|---|
| R01 | Launch clean offline installations. Reject missing or reused tickets, mismatched origins and unauthorised remote sessions. Confirm zero external connections before consent. |
| R02 | Start a second client and a competing owner. Verify exclusive storage ownership, editor reuse, headless UI denial and consistent CLI results while the host runs. |
| R03 | Connect two people, follow a view, disconnect during a change and reconnect. Preserve private selection and messages. Revoke access and verify reads, subscriptions, exports and conditional requests all stop. |
| R04 | Race two reviewers, try an unlisted operator and exercise a restricted review link. Exactly one valid decision wins. A contrary decision receives 409. A role alone cannot bypass a reviewer list. |
| R05 | Publish a newer file both before approval and between approval and swap. Reject the older candidate in each case. Revoke authority during work. The new publication remains intact. |
| R06 | Interrupt staging, promotion, transaction commit, delivery, pruning and a paid operation. Restart twice. Check every acknowledged write, unique output and obligation. Paid uncertainty never triggers a blind repeat. |
| R07 | Cancel one queued item while another runs. Exhaust origins, matching, queue and disk limits. Preserve cancellation, fair draining and counter recovery. |
| R08 | Corrupt one byte without changing size. Withhold damaged bytes across every read path. Verify healthy work continues. Remove historical evidence deliberately and check 410 after re-upload. |
| R09 | Back up under load. Reject a damaged restore. Restore a healthy copy and restart twice. Zero external actions or public reads before reviewed resume. Reject a stale recovery plan. |
| R10 | Attempt an unsafe archive, embedded active content and disallowed destinations across redirects. Reject violations without losing user work or exposing credentials. |
| R11 | Upgrade an active, a formerly paused and a partially migrated project. Check byte identity, effective grants, private threads and old model choices. Verify legacy View conversion and explicit restore. |

## 57 Delivery and release decisions

### Implementation order

| Stage | Evidence required to move on |
|---|---|
| 1 · Preserve existing work | Replay v2.3 and v2.4 projects on copies. Verify files, transaction history, recovery and per-action permissions. Open a fresh project with local work immediately available. |
| 2 · Make sources visible | Complete the three offline examples. Inspect every source before running anything. Trace each served value to its input. |
| 3 · Unify AI | Test first launch, resolve one default, verify the actual context and complete the River levels question with follow-ups. |
| 4 · Improve conversation | Show real progress, streaming, sources and cancellable turns. Test proposed changes, read-only questions and verified search. |
| 5 · Replace the old interface | Deliver Home, individual tool editors, canvas, accessible navigation and human language. Remove legacy sidebars and controls. |
| 6 · Keep and share useful views | Run [§63](#63-acceptance--views-and-time) across Views, clock and deep links. Check phone decisions, collaboration and role-specific landing Views. |
| 7 · Qualify the release | Test installed builds on each target. Publish the evidence matrix, known limits, performance measurements, upgrade instructions and recovery rehearsal. |

### Definition of done

Run [§53](#53-acceptance--the-experience)–56 and [§63](#63-acceptance--views-and-time) on the standard download for each relevant target. Include an actual M2 Pro, the Windows desktop launcher and Linux headless operation. Report every case as passed, failed, blocked or untested with build identity and reproducible evidence. A simulated provider alone cannot qualify live search.

Stop release for wrong published bytes, lost accepted work, duplicate external effects, unapproved data transfer, unauthorised access, broken recovery or destructive upgrades. Document missed performance targets before any speed claim.

The final demonstration is a handover. A colleague opens a sample, explains its sources, asks about an exception, tests a change, shares a view and returns to an older result without needing a developer to interpret the screen.

## 58 An exact moment

One moment has two coordinates. The state cursor selects what AUTO had recorded. The viewing time sets the clock for that state. Several instants can share one set of files.

| Request | How the host resolves it |
|---|---|
| Follow now | Read the current head state, project sequence and host time together. Refresh the clock on each relevant boundary, even between transactions. |
| Seek by time | Use the greatest project sequence recorded by that instant on the selected timeline. Preserve the instant, including time between events. |
| Choose an event | Use that event’s sequence and recording time. Step through timestamp ties in sequence order. |
| Reopen a pair | Use the supplied cursor and exact clock. A saved marker, frozen instrument or fork origin carries both. An older cursor alone uses its recorded time. |

### Transport

Pass `at` and `time` in editor URLs, read queries or JSON bodies. Use `--at` and `--time` in the CLI. For `GET P/location` set `view` to the View ID or omit it for the canvas. A timestamp alone in `at` selects by time. Markers resolve saved pairs. With two parameters, `at` must be a state cursor. Use UTC RFC 3339 with up to six fractional digits. Return both values in every historical response.

```json
{"at":"b1.134","time":"2026-12-16T14:47:00Z",
 "recorded_at":"2026-12-16T14:45:00Z","zone":"America/New_York"}
```

### Consistency

Use nondecreasing recorded times. The clock must fall between the selected transaction and the next, or the current host time at the tip. At a boundary the explicit sequence breaks ties. Reject future, pre-creation, conflicting or malformed pairs with 422. Honour issued moments through clock corrections. Label missing evidence. Never retarget a link.

Bind pagination, caches, chat evidence and both sides of a comparison to their resolved pairs. Recheck present rights. A historical clock can explain an expired publication. It cannot restore access or authorise a decision.

## 59 Timeline scale and gestures

The bar always measures elapsed time. Keep quiet intervals at their real width.

### Fit recent

End at the present. Find the eight latest distinct times with changed data, publications, decisions, failures or saved edits. Ignore transient activity. Fit from the oldest of those times using the smallest span below that covers it. With fewer than two times, start from project creation. For longer histories, double the largest span until it fits.

```text
5 min   15 min   30 min   1 h   3 h   6 h   12 h
1 day   3 days   7 days   14 days   28 days   56 days
```

Use elapsed 24-hour days for scale. A five-minute session fits five minutes. Eight weekly changes ending today fit 56 days. Fade the outer 16 px only where off-screen history exists. Group overlapping marks, expose their time range and count, and allow individual steps. Show a quiet empty line before the first change.

Fit on open unless a manual span is saved for this person, project and View. Advance the right edge while following. Never change scale during a gesture except on explicit zoom. Centre a frozen link within the available range. Back to now retains manual scale.

### Where a gesture starts

| Target | Behaviour through release and momentum |
|---|---|
| Canvas | Two fingers pan in both axes. Pinch zooms about the pointer. A mouse wheel zooms. |
| Clock bar | Drag or slide two fingers horizontally to seek. Pinch changes the span about the indicated time. Offer zoom buttons, arrow steps and a date field. |
| Chat, list or editor | Preserve native scrolling, selection, typing and browser shortcuts. |

In the spatial editor set `overscroll-behavior-x: none` on `html` and `body`, plus `overscroll-behavior: none` on the workspace boundary. Attach local non-passive wheel listeners to canvas and clock. Claim the first consumed event, stop propagation and call `preventDefault()` whenever cancelable. Keep ownership through inertia.

Capture drags locally with `touch-action: none` on gesture surfaces. Release on up, cancel, lost capture or blur. Remove guards on exit. Test real devices under [§63](#63-acceptance--views-and-time).

## 60 Several sources in one View

A warehouse operator can select a stock count and see the corresponding receipt beside it. Both files remain independently inspectable. The signed difference comes from the saved Transform in [§48](#48-inventory-check).

```toml
[[views]]
key = "warehouse"
title = "Stock check"
source = "asset:counts/counts.json"
row_key = "warehouse_date"

[[views.items]]
key = "counted"
kind = "table"
select = "delivery"
select_field = "warehouse_date"

[[views.items]]
key = "received"
kind = "table"
source = "asset:receipts/receipts.json"
row_key = "warehouse_date"
filter = "$selection.delivery == null or .warehouse_date == $selection.delivery"
```

### Binding rules

Use `slot:name` for a publication, `asset:box/file` for an authored file and `output:box/file` for the current output. Resolve project-local keys to stable identities when saving. A missing current output stays missing. Surface last success separately. Preserve bindings on rename and through export.

By default, an item inherits the View source and row key. An explicit source replaces that binding and requires its own row key for keyed rows. A View may omit its source when all data items supply one. Actions bind to existing operations. Check sources, types, identities, field names and access before resolving bytes.

Resolve all items set to Follow at a single moment. Each frozen item carries its own labelled pair. Preserve the pair across edits, comparisons and reopening. If one source is unavailable, label it and dependent items. Keep independent results visible.

### Linked selection

A chart emits its group key. A table emits its declared field. Require one writer per selection name and matching scalar types. A click sets the value, clearing sets null. Re-evaluate dependent items together. Reject cycles. If the selected key disappears, explain the loss and offer Clear. Never widen the results silently. Filtering a display cannot create a join or start a box.

## 61 View expressions in jaq

Use the same versioned jaq parser as Transform. Validate each View predicate against a small set of permitted syntax before evaluation. Expose the allowed syntax and its version to the editor and assistant. A person can construct a filter with field and value controls.

| Input | Meaning inside a predicate |
|---|---|
| `.` | One typed row from this item’s resolved source. |
| `$selection` | A read-only object of declared scalar selections. Each starts at null. |
| `$cursor_time` | A read-only object with `utc`, `date` and `zone` for the resolved viewing time. Date is an ISO calendar date in the saved project zone. |
| `$days_until` | For each field in `dates`, the signed difference in calendar days between its local date and `$cursor_time.date`. Today is zero. |

### Evaluation

Allow scalar literals, static field paths, the variables above, parentheses, equality, ordered comparisons and boolean `and` and `or`. Use jaq precedence. Require compatible scalar types, boolean operands and exactly one boolean result. Allow explicit null equality. Check ordered comparisons for compatible, non-null values. Reject undeclared paths, dynamic access, interpolation, streams, updates, imports, calls, recursion, I/O and every other construct.

```jq
$selection.region == null or .market == $selection.region
```

```jq
$days_until.expires_at >= 0 and $days_until.expires_at <= 3
```

Filter before grouping or rendering. Highlight surviving rows. Interpret a date-only field as local to the project and convert a timestamp to the same zone first. Use the project’s versioned time zone rules at that state. Missing dates or incompatible fields give an explicit Unavailable reason for the affected calculation. Preserve the row for inspection.

Limit each predicate to 2 KiB of UTF-8, 128 syntax nodes and depth 16. Bound the query by rows, time and memory. Return a scoped error on exhaustion. Never silently omit rows from a total. Save the evaluator version with the View. Convert recognised older predicates on import and test equivalence. Flag unresolved expressions for repair while retaining the original source.

## 62 An offer crosses midnight

Use the authorised sample in [§47](#47-lease-offers) with its project zone set to America/New_York. For this check, advance the sample clock independently of the machine. Publish the three qualifying rows on 16 December at noon. The project stays idle through 19 December. The last transaction is `b1.206`.

### Two links to the same file

```text
/projects/p9/views/v6?at=b1.206&time=2026-12-19T04:59:59Z
/projects/p9/views/v6?at=b1.206&time=2026-12-19T05:00:00Z
```

| New York time | Days to expiry | What the operator sees for QX60 |
|---|---|---|
| 18 Dec, 11:59:59 pm | 0 days | Expires today. The three-day highlight is on. |
| 19 Dec, midnight | −1 day | Expired. The three-day highlight is off. |

The offer is valid through the expiry date. Its row stays in the published file until an authorised replacement or withdrawal. The View must preserve what the recipient could actually read. An expired offer and an expired download link are separate facts.

### Ask at either moment

Select the QX60 and ask “Why is this still here?” At the second instant the answer should read like this.

> The QX60 expired at the end of 18 December in New York. It’s still in the file published on 16 December. No replacement has been published since then.

Link the answer to the expiry field and publication. Show the time at which the question was asked separately from the time it concerns. Keep the earlier link unchanged after new answers, later publications or a change to the View.

### Clock behaviour

At the live midnight boundary refresh the display, even with the editor idle. Create no new transaction, delivery, approval or publication just to update a date. A frozen View stays still. A return to now resolves fresh data and permissions. Count local calendar days across daylight-saving changes. Measure elapsed ages with UTC instants.

## 63 Acceptance · Views and time

Use the shipping editor, CLI and API with the same saved examples. Record each result separately. Capture the relevant clock, source identities, expected answer and actual behaviour.

| ID | Exercise and required result |
|---|---|
| V01 | Place [§60](#60-several-sources-in-one-view) on a canvas. Select one warehouse date, then clear it. Counts and receipts resolve independently at the same moment. The selection changes only the displayed rows. No file or execution is created. |
| V02 | Reorder, rename and remove a source. Preserve row identity. Show any missing value and its reason. Respect revoked access on refresh. A frozen comparison remains clearly dated. |
| V03 | Round-trip both Views in TOML and a bundle. Compare previews, saved results, chart selections and role access in browser and CLI. Unknown sources, mismatched types and selection cycles fail validation. |
| V04 | Run [§61](#61-view-expressions-in-jaq) with cleared and selected regions, missing dates, non-boolean results and disallowed expressions. Check identical host results, visible errors and bounded evaluation. |
| V05 | Replay [§62](#62-an-offer-crosses-midnight) across midnight. Verify one cursor, two clocks, distinct highlights and answers, unchanged bytes and no automatic work. Repeat across both daylight-saving changes and with a different viewer zone. |
| V06 | Share, reload, compare and reopen two instants between events. Exercise equal timestamps, legacy cursor links, invalid pairs and a pruned file. Never substitute the current result. |
| V07 | Fit empty, five-minute, six-month weekly and dense histories. Check spans, proportional gaps, fades, event groups, keyboard stepping, manual zoom and Back to now. |
| V08 | Pan, scrub, pinch, reverse, cross surfaces and release with momentum in Safari and Chromium on a Mac trackpad. No swipe navigation, double handling or layout jump. Confirm browser controls and native editor scrolling still work. |
| V09 | Open a historical link on desktop and phone. Check tint, hollow marks, stationary readings, readable errors, announced time and disabled actions. Keep cues visible after the bar lowers. |
| V10 | Skip setup. Connect from chat and Home. Cancel once and enter a key once. Retain the draft and subject without restart or automatic send. Test denied users, explicit AI off and unavailable storage. |

## 64 Reference material

This edition specifies required behaviour. External services change independently. Verify the exact production route and options as part of release qualification. Links below support implementation and review.

### Project evidence

- **AUTO v2.4 and the v2.5 design reviews**. Product scope, key setup, instruments, Views, exact historical moments and gesture handling.
- **Operator review of the v2.3 build**, including the River levels conversation. Source for the revised launch, project awareness, source visibility, Home, editing and history requirements.
- **Development handoff**. `docs/VALIDATION.md`, `docs/EVALUATION.md`, `scripts/extraction-cases.json`, `examples/leases.csv` and `crates/server/src/routes/samples.rs`. These supply earlier tests and sample inputs.

### Service and implementation references

- [OpenRouter · Muse Ember 1.1](https://openrouter.ai/meta/muse-ember-1.1) · Model identity and provider listings.
- [OpenRouter · Web search](https://openrouter.ai/tool/web-search/) · Search engines and the separate search operation.
- [OpenRouter · Search controls](https://github.com/OpenRouterTeam/docs/blob/main/guides/features/server-tools/web-search.mdx) · Query limits, filters and evidence.
- [OpenRouter · Provider routing](https://openrouter.ai/docs/guides/routing/provider-selection) · Route restrictions and supported parameters.
- [SQLite · PRAGMA reference](https://www.sqlite.org/pragma.html#pragma_synchronous) · Connection settings and durability.
- [OWASP · Request forgery prevention](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html) · Browser session protection.
- [OWASP · Outbound request controls](https://cheatsheetseries.owasp.org/cheatsheets/Server_Side_Request_Forgery_Prevention_Cheat_Sheet.html) · Host and destination validation.

### Interaction references

- [W3C · WCAG 2.2](https://www.w3.org/TR/WCAG22/) · Keyboard, focus, colour and accessible alternatives.
- [MDN · Wheel events](https://developer.mozilla.org/en-US/docs/Web/API/Element/wheel_event) and [MDN · Pointer capture](https://developer.mozilla.org/en-US/docs/Web/API/Element/setPointerCapture) · Gestures and cancellation.

- [CSS overscroll behaviour](https://www.w3.org/TR/css-overscroll-1/) and [WebKit issue 240183](https://bugs.webkit.org/show_bug.cgi?id=240183) · Browser navigation during gestures.
- [AI Elements · Task](https://elements.ai-sdk.dev/components/task) and [AI Elements · Sources](https://elements.ai-sdk.dev/components/sources) · Collapsible progress and evidence patterns. The visual references supplied for AUTO guide materials, spacing and motion. These examples impose no frontend dependency.
