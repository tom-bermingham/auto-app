# AUTO assistant

## Try a project without a provider

Start `auto serve` and leave it running. In a second terminal, run

    auto project create Northeast --example lease-offers
    auto chat northeast --subject "Prepare the New York file"

Use the slug from the first result and the thread `id` from the second. In these examples, replace `THREAD`, `PROPOSAL`, `HEAD` and `HASH` with values from the responses.

    auto ask northeast THREAD "Prepare current New York leases every weekday" --model offline
    auto ask northeast THREAD "The state" --model offline
    auto ask northeast THREAD "What if only QX60 leases qualified?" --model offline
    auto ask northeast THREAD "Why was row 5 excluded?" --model offline
    auto thread show northeast THREAD

The geography question appears first. Choosing the state inspects the actual sample CSV, includes IDs 1, 2 and 3, excludes 4 and 5 and holds 6. The QX60 projection keeps ID 1. It leaves the existing proposal in place. Row explanations for this sample refer to the active-status, NYC and Albany rule.

Read `response.proposal` on the second turn. Inspect its `patch`, `expected_head`, `digest` and `target_branch` before applying.

    auto proposal show northeast PROPOSAL
    auto proposal apply northeast PROPOSAL --expected-head HEAD --digest HASH
    auto ask northeast THREAD "Show offers by region and highlight expiring leases" --model offline

A change proposed on `main` creates a draft branch when accepted. The thread follows that branch. Further accepted edits on it update the same draft. Use History to compare and merge. Publication, schedules and external requests require separate decisions. The sample remains paused until enabled.

## Local commands and inspection

The `offline` profile uses deterministic rules. Try these prompts with a CSV selected or target its tool with `--box ID`.

| Prompt | Result |
| --- | --- |
| `Group by market` | Propose a linked grouped chart and table for an existing column. |
| `Filter status = active` | Check exact text equality in an existing column and preview a local transform. A small matching dataset can be included as a test fixture in the proposed patch. |
| `Brief: A manager checks every change.` | Propose appending a paragraph to the project brief. |
| `Rename this to Stock counts` | Propose a new label for the selected tool. |
| `Weekdays at 08:00` | Propose an America/New_York weekday timer. Choose the live source separately. |
| `Project status` | Summarize the selected project cursor. |

CSV inspection is bounded to 2 MiB, 10,000 rows and 100,000 cells. Current inspection can use your own staged CSV or a bundled fixture. A historical question such as `auto ask northeast THREAD "Project status" --at main@15` uses recorded evidence. Pick an existing cursor. Historical changes require branching. Unrecognized free-form instructions in local rules mode may become brief proposals.

Threads start private. `auto thread share northeast THREAD` grants project visibility. `--private` restores owner-only access. Use `auto ask northeast THREAD "Ready for review" --human` to leave a message without invoking a model. `auto thread list northeast` shows accessible threads. `auto turn cancel northeast TURN` cancels a running turn. Treat an interrupted provider call as potentially billable. Delete a thread with `auto thread delete northeast THREAD`. Usage receipts remain for budget enforcement.

## Routes and egress

`auto model list` shows profiles. `offline` needs no model. `local` requires the verified sidecar and native worker. See [Local inference](COMPLETE.md). The OpenRouter profiles are `qwen`, `ember`, `grok` and `openai`. Profile descriptions come from configuration. Provider availability and support for the chosen reasoning or retention options are checked by the provider at request time.

For the normal setup use the [first launch instructions](../README.md). The following optional CLI commands let an administrator restrict individual projects. Keep credentials out of command arguments, prompts and JSON policy files. The following examples use a credential named `OPENROUTER_API_KEY`. Replace the policy in one operation. Use the JSON argument or pipe the policy document to `auto model configure northeast -`.

    auto secret set OPENROUTER_API_KEY --project northeast
    auto model configure northeast '{"routes":["ember","qwen"],"credential_ref":"OPENROUTER_API_KEY","daily_requests":20,"daily_tokens":75000}'
    auto model policy northeast
    auto model use northeast ember --reasoning medium
    auto ask northeast THREAD "Suggest a project brief for this job"

Before a remote turn, inspect the returned `route` and `scope`. The scope shows the question, how the project is set up, the brief and any supplied excerpt. It also states that the model may look things up while it answers. Those lookups can read tool settings, project files, recent runs, errors and recent changes. Earlier turns in the same thread are included. Credentials, headers and URL queries are removed. The host also sends its fixed instructions. The HTTP caller may include `excerpt` up to 4 KiB. Each answer lists what was read in `response.looked_at`. To proceed, repeat the same request with the returned digest.

    auto ask northeast THREAD "Suggest a project brief for this job" --confirm-egress DIGEST
    auto model usage northeast
    auto model use northeast offline

A changed message, cursor, parent turn, policy or route requires a new preview. A request consumes budget at admission. The daily token guard conservatively reserves space from request bytes plus an output allowance. Usage receipts include reported counts and cost when available. It is a usage guard, with monetary limits managed at the provider. For OpenRouter strict routing, set `"zdr":true`. To disable remote assistant routes replace the policy with `{"routes":[]}`.

A single custom OpenAI-compatible endpoint can also be configured. For example, allow the desired loopback origin when starting the host, then configure a model that supports JSON object responses. Replace `my-model` with its exact response model ID.

    auto serve --http-allowlist 127.0.0.1:11434
    auto model configure northeast '{"routes":["custom"],"endpoint":"http://127.0.0.1:11434/v1","custom_model":"my-model"}'
    auto model use northeast custom

Server endpoints outside loopback must use HTTPS. A custom key can be referenced with `custom_credential_ref`. Every request outside AUTO's private worker goes through the confirmation step. Remote models can look things up, answer, ask a question, and propose adding, changing, connecting or removing several tools at once, as well as views and brief changes. The local model has a smaller set: answers, brief changes, renames, grouping and filtering. The host checks every proposal and nothing changes until a person applies it. New tools that act outside the project start turned off. Model IDs, reasoning options and tool support vary by service. A dropped connection, a rate limit or a server error is retried once. There is no provider substitution.

## HTTP equivalents

Use `/api/v2`, authenticated project access and a fresh `Idempotency-Key` per mutation. Reuse a key only when retrying the identical request. Each new confirmation uses a fresh key. In the table `P` means `/projects/{project}`.

| Method and path | Body or result |
| --- | --- |
| `GET /models`, `GET /models/{key}` | Profiles and model details |
| `GET P/ai-policy`, `PUT P/ai-policy` | Read or replace policy. PUT accepts the JSON shown above. |
| `PUT P/preferences/model` | `{"model":"ember","reasoning":"medium"}` |
| `GET P/usage` | Latest 250 receipts for this actor |
| `POST P/threads` | `{"branch":"main","subject":"New York"}` |
| `GET P/threads`, `GET P/threads/{id}` | Latest 250 threads and up to 100 recent turns in a thread |
| `PUT P/threads/{id}/visibility` | `{"visibility":"project"}` or `{"visibility":"private"}` |
| `DELETE P/threads/{id}` | Delete as owner |
| `POST P/threads/{id}/messages` | `{"model":"offline","message":"Filter status = active","selection":{"box_id":"BOX"}}`. Optional fields include `at`, `kind:"human"`, `reasoning`, `excerpt`, `confirm_egress:true` and `egress_digest`. |
| `GET P/turns/{id}`, `POST P/turns/{id}/cancel` | Inspect or cancel |
| `GET P/proposals/{id}` | Typed patch and preconditions |
| `POST P/proposals/{id}/apply` | `{"expected_head":"HEAD","digest":"HASH"}` |
| `POST P/proposals/{id}/dismiss` or `/refresh` | Close the proposal or recompute an offline proposal. Model requests require explicit resubmission. |

The message endpoint waits for its complete structured response. Send `Accept: text/event-stream` to follow it live as `turn`, `step`, `delta`, `reset`, `done` and `error` events. `POST /api/projects/{id}/restore` brings back an archived project. Ready proposals expire after 24 hours. A conflict returns `409 proposal_stale`. Review the changed project and refresh or resubmit before accepting. Assistant policies govern conversational turns. Operational AI search and prompt boxes have their own explicit provider settings.
