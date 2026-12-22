import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { api, useResource, warn } from "./hud/client";
import {
  eventLabel,
  formatProjectTime,
  localZone,
  noise,
} from "./Clock";
const pretty = (v: any) => JSON.stringify(v, null, 2);
export function Logbook({ chosen, pid, timeline, at, go, lock, earlier }: any) {
  const path = "v2/projects/" + pid;
  const [data, show] = useState<any>(),
    [naming, name] = useState("");
  const preview = useResource(
    path + "/snapshot?at=" + encodeURIComponent(at || "main"),
  );
  const zone = localZone();
  const day = { includeDate: true, includeZone: false, browserZone: zone };
  const live = timeline?.branches?.find((b: any) => b.name === "main");
  const branch = preview?.branch || "main";
  function post(op: string, v: any) {
    return api(path + "/" + op, "POST", v)
      .then((r) => {
        if (v.dry_run) show({ preview: r, op, request: v });
        else {
          warn("Saved to history");
          go(
            op === "merges" || op === "reverts"
              ? ""
              : op === "branches"
                ? v.name
                : at,
          );
        }
      })
      .catch(warn);
  }
  return (
    <>
      {preview && (
        <>
          <p>
            {at ? (branch !== "main" && at === branch ? "Draft" : "Looking back") : "Latest change"} ·{" "}
            {formatProjectTime(preview.recorded_at_ms, zone, day)}
          </p>
          <div className="line">
            {!lock &&
              (naming ? (
                <form
                  className="inline-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    const s = String(
                      new FormData(e.currentTarget).get("name"),
                    ).trim();
                    if (!s) return;
                    post(naming, {
                      name: s,
                      at: chosen?.cursor || at || "main",
                      time: chosen?.time,
                      message: s,
                    });
                    name("");
                  }}
                >
                  <input
                    name="name"
                    autoFocus
                    required
                    aria-label="Name"
                    placeholder={
                      naming === "branches"
                        ? "Name this draft"
                        : "Name this moment"
                    }
                    onKeyDown={(e) => {
                      if (e.key !== "Escape") return;
                      e.stopPropagation();
                      name("");
                    }}
                  />
                  <button className="primary">Save</button>
                </form>
              ) : (
                <>
                  <button onClick={() => name("commits")}>
                    Save this moment
                  </button>
                  <button onClick={() => name("branches")}>Start a draft</button>
                </>
              ))}
            {at && (
              <button
                onClick={() =>
                  api(
                    path + "/diff?from=" + encodeURIComponent(at) + "&to=main",
                  )
                    .then((diff) => show({ preview: diff }))
                    .catch(warn)
                }
              >
                Compare with now
              </button>
            )}
            {at && !lock && live && (
              <button
                onClick={() =>
                  branch === "main"
                    ? post("reverts", {
                        branch: "main",
                        at,
                        expected_head: live.head,
                        dry_run: true,
                      })
                    : post("merges", {
                        branch: "main",
                        source: branch,
                        source_head: preview.head,
                        expected_head: live.head,
                        dry_run: true,
                      })
                }
              >
                {branch === "main" ? "Preview restore" : "Review draft"}
              </button>
            )}
          </div>
        </>
      )}
      {data && (
        <>
          <Changes
            data={data}
            rerun={(resolutions: any) =>
              post(data.op, { ...data.request, resolutions })
            }
          />
          {data.op && !data.preview.conflicts?.length && (
            <button
              className="primary"
              onClick={() => post(data.op, { ...data.request, dry_run: false })}
            >
              {data.op === "merges"
                ? "Apply draft"
                : "Restore as a new version"}
            </button>
          )}
        </>
      )}
      <h3>Saved moments and drafts</h3>
      <div className="line">
        {timeline?.branches?.map((b: any) => (
          <button
            key={b.name}
            onClick={() => go(b.name === "main" ? "" : b.name)}
          >
            {b.name === "main"
              ? "Now"
              : b.name.startsWith("draft")
                ? "Draft " + (timeline.branches.indexOf(b) + 1)
                : b.name}
          </button>
        ))}{" "}
        {timeline?.commits?.map((c: any) => (
          <button key={c.name} onClick={() => go(c.name)}>
            {c.name}
          </button>
        ))}
      </div>
      <h3>Recorded changes</h3>
      {timeline?.history?.filter((e: any) => !noise.test(e.kind)).map((e: any) => (
        <button className="row" key={e.seq} onClick={() => go(e.cursor)}>
          <small>
            {formatProjectTime(e.recorded_at_ms, zone, day)}
          </small>
          <span>{eventLabel(e)}</span>
        </button>
      ))}
      {timeline?.history?.at(-1)?.seq > 1 && (
        <button onClick={earlier}>Load earlier changes</button>
      )}
    </>
  );
}
function Changes({ data, rerun }: any) {
  const [layout, include] = useState(true);
  const [picks, pick] = useState<Record<string, string>>({});
  useEffect(() => pick({}), [data]);
  const v = data.preview;
  const left = v.from || "main",
    right = v.to || "Proposed";
  const rows = [
    ...(v.changes ?? []),
    ...(v.observations ?? []).map((c: any) => ({ ...c, category: "observed" })),
  ].filter((c) => layout || !["presentation", "layout"].includes(c.category));
  return (
    <section>
      {v.conflicts?.length > 0 && (
        <>
          <h3>Choose each conflicting value</h3>
          {v.conflicts.map((c: any) => (
            <div key={c.path}>
              <code>{c.path}</code>
              <div className="compare-side">
                {["ours", "theirs"].map((k) => (
                  <pre key={k}>
                    {c[k + "_deleted"] ? "Deleted" : pretty(c[k])}
                  </pre>
                ))}
              </div>
              <div className="compare-side">
                {["ours", "theirs"].map((k) => (
                  <button
                    key={k}
                    aria-pressed={picks[c.path] === k}
                    onClick={() => pick({ ...picks, [c.path]: k })}
                  >
                    {k === "ours" ? "Keep main" : "Take " + data.request.source}
                  </button>
                ))}
              </div>
            </div>
          ))}
          <button
            disabled={v.conflicts.some((c: any) => !picks[c.path])}
            onClick={() => rerun(picks)}
          >
            Check resolved merge
          </button>
        </>
      )}
      <div className="line">
        <h3>{rows.length} changes</h3>
        <label className="line">
          <input
            type="checkbox"
            checked={layout}
            onChange={(e) => include(e.target.checked)}
          />
          Include layout
        </label>
      </div>
      <div className="compare-side">
        <b>{left}</b>
        <b>{right}</b>
      </div>
      {rows.map((r: any, i: number) => (
        <details key={i} open={i < 3}>
          <summary>
            {r.category} · {r.op} · {r.path}
          </summary>
          <div className="compare-side">
            <pre>{r.op === "add" ? "—" : pretty(r.before)}</pre>
            <pre>{r.op === "remove" ? "—" : pretty(r.after)}</pre>
          </div>
        </details>
      ))}
    </section>
  );
}
export function Brief({ pid, at, lock, close }: any) {
  const path = "v2/projects/" + pid;
  const [results, report] = useState<any>();
  const doc = useResource(
    path + "/brief" + (at ? "?at=" + encodeURIComponent(at) : ""),
  );
  if (!doc) return <p>Loading…</p>;
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        const f = new FormData(e.currentTarget);
        try {
          api(path + "/edits", "POST", {
            branch: "main",
            expected_head: doc.head,
            patch: {
              brief: f.get("brief"),
              items: JSON.parse(String(f.get("items"))),
              tests: JSON.parse(String(f.get("tests"))),
            },
          })
            .then(() => {
              close();
              warn("Brief saved");
            })
            .catch(warn);
        } catch (err) {
          warn(err);
        }
      }}
    >
      <p>What this project does and why.</p>
      <textarea
        name="brief"
        aria-label="Brief"
        readOnly={lock}
        defaultValue={doc.brief}
        rows={11}
        placeholder="Describe the job, who owns it and what must be reviewed…"
      />
      {["items", "tests"].map((k) => (
        <details key={k}>
          <summary>{k === "tests" ? "Example tests" : "Open items"}</summary>
          <textarea
            name={k}
            readOnly={lock}
            defaultValue={pretty(doc[k] || [])}
            rows={6}
          />
        </details>
      ))}
      {results && <pre>{pretty(results)}</pre>}
      {!lock && (
        <div className="line">
          <button
            type="button"
            onClick={() =>
              api(path + "/tests", "POST", {})
                .then(report)
                .catch(warn)
            }
          >
            Run saved tests
          </button>
          <button className="primary">Save brief</button>
        </div>
      )}
    </form>
  );
}
// The project endpoint applies a merge patch. Emit explicit tombstones for deleted fields.
function configPatch(before: any, after: any): any {
  if (!after || typeof after !== "object" || Array.isArray(after)) return after;
  const keys = new Set([...Object.keys(before ?? {}), ...Object.keys(after)]);
  return Object.fromEntries(
    [...keys].map((key) => [
      key,
      Object.hasOwn(after, key) ? configPatch(before?.[key], after[key]) : null,
    ]),
  );
}
export function Past({ box, graph, close, viewer, go }: any) {
  const branch = graph.branch;
  const [cfg, update] = useState(box.config.expression || ".");
  const canEdit = !viewer && branch && branch !== "main";
  const [test, report] = useState<any>();
  return (
    <aside
      className="panel dialog draft-tool"
      role="dialog"
      aria-label="Test a draft"
    >
      <header>
        <div>
          <small>Draft · Tests use saved inputs</small>
          <h2>{box.name}</h2>
        </div>
        <button onClick={close}>
          <X size={16} />
        </button>
      </header>
      <section className="scroll">
        <h3>Rule</h3>
        <textarea
          disabled={!canEdit}
          rows={12}
          value={cfg}
          onChange={(e) => update(e.target.value)}
        />
        {canEdit && (
          <button
            onClick={() => {
              try {
                api("v2/projects/" + graph.project.id + "/edits", "POST", {
                  branch,
                  expected_head: graph.head,
                  patch: {
                    boxes: {
                      [box.id]: {
                        config: configPatch(box.config, {
                          ...box.config,
                          expression: cfg,
                        }),
                      },
                    },
                  },
                })
                  .then(() => go(branch))
                  .catch(warn);
              } catch (e) {
                warn(e);
              }
            }}
          >
            Save rule to draft
          </button>
        )}
        {test && <pre>{pretty(test)}</pre>}
        <h3>Saved inputs</h3>
        <p>
          Choose a previous result to test your saved rule. This leaves the
          published file alone.
        </p>
        {graph.executions
          ?.filter((x: any) => x.box_id === box.id)
          .map((r: any) => (
            <details key={r.id}>
              <summary>
                {r.state} · {formatProjectTime(r.queued_at, localZone())}
              </summary>
              <p>{r.error_detail || "Saved input"}</p>
              {canEdit && (
                <button
                  onClick={() =>
                    api(
                      "v2/projects/" +
                        graph.project.id +
                        "/boxes/" +
                        box.id +
                        "/tests",
                      "POST",
                      { branch, execution_id: r.id },
                    )
                      .then(report)
                      .catch(warn)
                  }
                >
                  Test saved rule here
                </button>
              )}
            </details>
          ))}
      </section>
    </aside>
  );
}
export function Review({ pid, run, close }: any) {
  const path = "v2/projects/" + pid + "/executions/" + run.id;
  const review = useResource(path + "/review");
  const [comment, set] = useState(""),
    [busy, pending] = useState(false);
  if (!review) return <p>Loading review…</p>;
  function decide(decision: string) {
    pending(true);
    api(path + "/submit", "POST", {
      decision,
      version: review.version,
      comment,
    })
      .then(() => {
        close();
        warn("Decision recorded");
      })
      .catch(warn)
      .finally(() => pending(false));
  }
  return (
    <>
      <p>
        {review.slot} · Review {review.version}
      </p>
      <div className="review-columns">
        {["live", "proposed"].map((s) => (
          <div key={s}>
            <h3>{s}</h3>
            {review[s]?.length ? (
              <pre>{pretty(review[s])}</pre>
            ) : (
              <p>No file</p>
            )}
          </div>
        ))}
      </div>
      <details>
        <summary>Exact files and hashes</summary>
        <pre>{pretty(review.manifest)}</pre>
      </details>
      <input
        aria-label="Comment"
        placeholder="Optional comment"
        value={comment}
        onChange={(e) => set(e.target.value)}
      />
      <div className="line">
        {review.eligible === false ? (
          "A listed reviewer is required."
        ) : (
          <>
            <button disabled={busy} onClick={() => decide("reject")}>
              Reject
            </button>
            <button
              className="primary"
              disabled={busy}
              onClick={() => decide("approve")}
            >
              Approve
            </button>
          </>
        )}
      </div>
    </>
  );
}
