import { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  MessageCircle,
  Paperclip,
  ChevronDown,
  Plus,
  X,
  LoaderCircle,
  Settings2,
  Waves,
  Car,
  Boxes,
} from "lucide-react";
import Papa from "papaparse";
import { api, useResource, warn } from "./hud/client";
import { Presence } from "./Presence";
export const examples = [
  ["river-levels", "River levels"],
  ["lease-offers", "Lease offers"],
  ["inventory-check", "Inventory check"],
];
const glyphs = [Waves, Car, Boxes];
export function Composer({
  pid,
  graph,
  at,
  box,
  viewer,
  create,
  go,
  refresh,
  engine,
  clock,
  activeView,
  actor,
}: any) {
  const prompt = useRef<HTMLInputElement>(null),
    picker = useRef<HTMLInputElement>(null);
  const [thread, setThread] = useState(""),
    [turn, show] = useState<any>(),
    [busy, set] = useState(""),
    [showHistory, transcript] = useState(false),
    [selection, scope] = useState<any>({}),
    [asset, preview] = useState<any>(),
    [drag, drop] = useState(false),
    [text, change] = useState(""),
    [model, choose] = useState("offline");
  const [tick, update] = useState(0);
  const [effort, reason] = useState(""),
    [conversation, shared] = useState(false);
  const currentMessage = useRef("");
  const active = useRef(at);
  active.current = at;
  const hosted = model !== "local" && model !== "offline";
  async function cancel() {
    try {
      const data = await api(base + "/threads/" + thread);
      const waiting = data.turns.filter(
        (t: any) =>
          t.actor === actor &&
          t.message === currentMessage.current &&
          t.status === "running",
      );
      if (waiting.length !== 1)
        return warn("Wait for this turn to be admitted or finish.");
      await api(base + "/turns/" + waiting[0].id + "/cancel", "POST", {});
      warn("Cancelled. Any dispatched provider request remains on record.");
    } catch (e) {
      warn(e);
    }
  }
  const setup = useResource("v2/assistant", tick);
  const models = useResource("v2/models", tick)?.models || [];
  const memoKey = "auto.notes." + actor + "." + pid + "." + (at || "today");
  const [permit, grant] = useState<any>();
  const [connecting, connect] = useState(false);
  const [elapsed, wait] = useState(0);
  useEffect(() => {
    wait(0);
    if (!busy) return;
    const t = Date.now();
    const it = setInterval(
      () => wait(Math.round((Date.now() - t) / 1000)),
      1000,
    );
    return () => clearInterval(it);
  }, [busy]);
  async function link() {
    connect(true);
    try {
      const fresh = await api("v2/assistant", "POST", {});
      update((t) => t + 1);
      chosen.current = false;
      warn(
        fresh.connected
          ? "OpenRouter connected"
          : "You can connect later from Home.",
      );
    } catch (e) {
      warn(e);
    } finally {
      connect(false);
    }
  }

  const available = models.filter(
    (m: any) =>
      m.available &&
      m.key !== "offline" &&
      (setup?.mode === "openrouter"
        ? m.key !== "local" && m.key !== "custom"
        : m.key === "local" && setup?.mode === "local"),
  );
  const base = "v2/projects/" + pid;
  const log = useResource(
    showHistory && thread ? base + "/threads/" + thread : "",
    tick,
    showHistory ? 3000 : 0,
  );
  const threads = useResource(
    showHistory && pid ? base + "/threads" : "",
    tick,
  );
  useEffect(() => {
    if (log) shared(log.visibility === "project");
  }, [log?.visibility, thread]);
  const blank =
    !pid ||
    (!at && graph?.boxes?.length === 0 && !busy && !turn && !thread && !asset);
  useEffect(() => {
    if (!thread) shared(false);
  }, [thread]);
  const pathId = useRef(pid);
  const chosen = useRef(false);
  const appliedTo = useRef("");
  useEffect(() => {
    if (!setup || !models.length || chosen.current) return;
    const last = localStorage.getItem("auto.model." + actor + "." + pid);
    choose(
      last && (last === "offline" || available.some((m: any) => m.key === last))
        ? last
        : setup.default_model,
    );
  }, [setup, models.length, pid]);
  useEffect(() => {
    chosen.current = false;
    if (pid !== pathId.current) {
      setThread("");
      show(undefined);
      preview(null);
      scope({});
      change("");
      transcript(false);
    }
    pathId.current = pid;
  }, [pid]);
  useEffect(() => {
    scope({});
    preview(null);
    show(undefined);
    if (appliedTo.current !== at && !busy)
      setThread(sessionStorage.getItem(memoKey + ".thread") || "");
    if (!busy) change(sessionStorage.getItem(memoKey + ".message") || "");
    appliedTo.current = "";
    transcript(false);
  }, [memoKey]);
  useEffect(() => {
    if (thread && pid) sessionStorage.setItem(memoKey + ".thread", thread);
  }, [thread]);
  useEffect(() => {
    if (box) {
      scope({ box_id: box.id });
      preview(null);
    } else scope(asset ? { box_id: asset.id } : {});
  }, [box?.id]);
  useEffect(() => {
    const ask = (e: Event) => {
      scope((e as CustomEvent).detail || {});
      prompt.current?.focus();
    };
    window.addEventListener("auto-ask", ask);
    return () => window.removeEventListener("auto-ask", ask);
  }, []);
  async function ensure(name: string) {
    const id = pid || (await create(name));
    pathId.current = id;
    return id;
  }
  async function upload(f?: File) {
    if (!f || busy || at || viewer) return;
    set("Reading " + f.name);
    try {
      const id = await ensure(f.name.replace(/\.[^.]+$/, "") || "Untitled");
      const target = "projects/" + id;
      const c = engine?.center() || { x: 0, y: 0 };
      let y = c.y - 54;
      while (
        graph?.boxes?.some(
          (b: any) =>
            Math.abs(b.pos_x - c.x + 111) < 250 && Math.abs(b.pos_y - y) < 145,
        )
      )
        y += 164;
      const b = await api(target + "/boxes", "POST", {
        app_id: "asset_table",
        name: f.name,
        pos_x: c.x - 111,
        pos_y: y,
      });
      const form = new FormData();
      form.append("file", f);
      await api("boxes/" + b.box.id + "/assets", "POST", form);
      if (pathId.current !== id) return;
      const rows = /\.csv$/i.test(f.name)
        ? Papa.parse<string[]>(await f.slice(0, 256 * 1024).text(), {
            preview: 7,
            skipEmptyLines: true,
          })
        : null;
      const v = { name: f.name, id: b.box.id, rows };
      engine?.select(null);
      scope({ box_id: v.id });
      preview(v);
      refresh();
      prompt.current?.focus();
    } catch (err) {
      warn(err);
    } finally {
      set("");
    }
  }
  useEffect(() => {
    function over(e: DragEvent) {
      if (e.defaultPrevented || !e.dataTransfer?.types.includes("Files"))
        return;
      e.preventDefault();
      if (!at && !viewer) drop(true);
    }
    function leave(e: DragEvent) {
      if (!e.relatedTarget) drop(false);
    }
    function accept(e: DragEvent) {
      drop(false);
      if (e.defaultPrevented) return;
      e.preventDefault();
      upload(e.dataTransfer?.files[0]);
    }
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", accept);
    return () => {
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", accept);
    };
  });
  async function ask(message: string, human = false) {
    if (!message.trim() || busy) return;
    const remote = available.find((m: any) => m.key === model);
    const context = { ...selection, view: activeView || undefined };
    set("Reading " + (box?.name || graph?.project.name || "your request"));
    currentMessage.current = message;
    try {
      const id = await ensure(message.trim().slice(0, 46));
      const p = "v2/projects/" + id;
      const tid =
        thread ||
        (
          await api(p + "/threads", "POST", {
            subject: message.slice(0, 90),
            branch: graph?.branch || "main",
          })
        ).id;
      if (pathId.current !== id || active.current !== at) return;
      setThread(tid);
      set(
        remote
          ? "Preparing a question for " + remote.label
          : "Checking the project",
      );
      const request = {
        message,
        at:
          at && graph?.cursor && /[:@]|^b1\./.test(at)
            ? graph.cursor
            : at || "main",
        time: at && /[:@]|^b1\./.test(at) ? graph?.time : undefined,
        selection: context,
        model: human ? "offline" : model,
        kind: human ? "human" : undefined,
        reasoning: !human && hosted && effort ? effort : undefined,
      };
      const route = p + "/threads/" + tid + "/messages";
      let result = await api(route, "POST", request);
      if (result.status === "confirmation_required") {
        const allowed = await new Promise<boolean>((resolve) =>
          grant({ ...result, resolve }),
        );
        grant(null);
        if (!allowed || pathId.current !== id || active.current !== at) return;
        set("Waiting for " + (remote?.label || "OpenRouter"));
        result = await api(route, "POST", {
          ...request,
          confirm_egress: true,
          egress_digest: result.egress_digest,
        });
      }
      if (pathId.current === id && active.current === at) {
        if (result.status === "confirmation_required")
          throw Error(
            "The project changed. Ask again to check the updated information.",
          );
        sessionStorage.removeItem(memoKey + ".message");
        sessionStorage.removeItem(
          "auto.notes." + actor + "." + id + "." + (at || "today") + ".message",
        );
        show(result);
        transcript(human);
        change((v) => (v === text ? "" : v));
        update((t) => t + 1);
      }
    } catch (err) {
      warn(err);
    } finally {
      set("");
    }
  }
  const r = turn?.response;
  const proposal = r?.proposal;
  const disposition = (id: string) =>
    r?.included?.includes(id)
      ? "Included"
      : r?.excluded?.includes(id)
        ? "Excluded"
        : r?.held?.includes(id)
          ? "Held"
          : "";
  async function decide(op: string) {
    set(op === "apply" ? "Saving draft" : "Dismissing");
    try {
      const d = await api(
        base + "/proposals/" + proposal.id + "/" + op,
        "POST",
        { digest: proposal.digest, expected_head: proposal.expected_head },
      );
      show(undefined);
      update((t) => t + 1);
      if (d.cursor) {
        appliedTo.current = d.branch;
        go(d.branch);
        warn("Draft saved. Open History to compare your changes.");
      }
    } catch (err) {
      warn(err);
    } finally {
      set("");
    }
  }
  return (
    <>
      {permit && (
        <div className="shade">
          <section
            className="panel dialog"
            role="dialog"
            aria-label="Share with OpenRouter"
          >
            <h2>Send this to {permit.route.label}?</h2>
            <p>
              OpenRouter will receive your question and the project details
              below for this answer.
            </p>
            <div className="consent">
              <Context value={permit.scope} />
            </div>
            <footer className="project-actions">
              <button onClick={() => permit.resolve(false)}>Cancel</button>
              <button className="primary" onClick={() => permit.resolve(true)}>
                Send once
              </button>
            </footer>
          </section>
        </div>
      )}
      {drag && (
        <div className="dragShade">
          <Presence />
          Drop a file to inspect
        </div>
      )}
      {asset && (
        <section
          className={
            "sampleSheet panel" +
            (graph?.boxes?.length === 1 ? " isolated" : "")
          }
        >
          <header>
            <h2>{asset.name}</h2>
            <button
              title="Close file"
              onClick={() => {
                preview(null);
                scope({});
              }}
            >
              <X size={15} />
            </button>
          </header>
          <div className="scroll">
            {asset.rows && (
              <table>
                <tbody>
                  {asset.rows.data.map((row: string[], i: number) => (
                    <tr
                      key={i}
                      data-disposition={disposition(row[0]) || undefined}
                      tabIndex={i ? 0 : -1}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && i) e.currentTarget.click();
                      }}
                      className={selection.row_key === row[0] ? "chosen" : ""}
                      onClick={() => {
                        if (i === 0) return;
                        scope({ box_id: asset.id, row_key: row[0] });
                        prompt.current?.focus();
                      }}
                    >
                      {row.map((v, j) =>
                        i ? <td key={j}>{v}</td> : <th key={j}>{v}</th>,
                      )}
                      {r?.included &&
                        (i ? (
                          <td>{disposition(row[0])}</td>
                        ) : (
                          <th>Decision</th>
                        ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
          {asset.rows?.errors?.map((e: any) => (
            <p key={e.code}>
              {e.message} · row {e.row + 1}
            </p>
          ))}
          <small>
            Saved locally · {asset.rows ? "First rows" : "File"}
            {asset.rows && (
              <button
                onClick={() => {
                  engine?.select(asset.id);
                  window.dispatchEvent(
                    new CustomEvent("auto-lens", { detail: { box: asset.id } }),
                  );
                  preview(null);
                }}
              >
                Filter rows
              </button>
            )}
          </small>
        </section>
      )}
      <div
        className={
          "ask " + (blank ? "start" : "working") + (box ? " narrowed" : "")
        }
      >
        {blank && (
          <>
            <Presence />
            <h1>What should happen here?</h1>
          </>
        )}
        {showHistory && (
          <section className="answer panel transcript">
            <header>
              <h2>Conversations</h2>
              <button
                title="Close conversations"
                onClick={() => transcript(false)}
              >
                <X size={16} />
              </button>
            </header>
            <div className="line">
              {threads?.threads?.map((t: any) => (
                <button
                  key={t.id}
                  onClick={() => {
                    setThread(t.id);
                    show(undefined);
                  }}
                  className={thread === t.id ? "active" : ""}
                >
                  {t.subject}
                </button>
              ))}
              <button
                onClick={() => {
                  show(undefined);
                  sessionStorage.removeItem(memoKey + ".thread");
                  setThread("");
                  transcript(false);
                }}
              >
                <Plus size={13} />
                New
              </button>
            </div>
            {log?.turns.map((t: any) => (
              <details key={t.id}>
                <summary>
                  {t.actor === actor ? "You" : t.actor} · {t.message}
                </summary>
                <p>{t.response?.text}</p>
                <button
                  onClick={() => {
                    show(t);
                    transcript(false);
                  }}
                >
                  Inspect
                </button>
              </details>
            ))}
            {log && log.owner === actor && (
              <button
                onClick={() => {
                  if (confirm("Change visibility for the entire thread?"))
                    api(base + "/threads/" + thread + "/visibility", "PUT", {
                      visibility:
                        log.visibility === "project" ? "private" : "project",
                    })
                      .then(() => update((t) => t + 1))
                      .catch(warn);
                }}
              >
                {log.visibility === "project"
                  ? "Make private"
                  : "Share with project"}
              </button>
            )}
          </section>
        )}
        {!showHistory && (turn || busy) && (
          <section className="answer panel" aria-live="polite">
            <header>
              <Presence small />
              <b>{busy || turn?.message}</b>
              {busy && elapsed > 0 && <small>{elapsed}s</small>}
              {busy ? (
                <>
                  <LoaderCircle className="busy" size={17} />
                  {thread &&
                    busy !== "Saving draft" &&
                    busy !== "Dismissing" && (
                      <button onClick={cancel}>Cancel</button>
                    )}
                </>
              ) : (
                <button title="Hide answer" onClick={() => show(undefined)}>
                  <ChevronDown size={16} />
                </button>
              )}
            </header>
            {!busy && r && (
              <>
                <p className="reply">{r.text}</p>
                {(turn.receipt || r.evidence?.length > 0) && (
                  <details>
                    <summary>
                      {turn.receipt?.route?.key === "offline"
                        ? "On this computer"
                        : turn.receipt?.route?.label || "Project"}{" "}
                      · See what was available
                    </summary>
                    <div className="line evidence">
                      {r.evidence?.map((b: any) => (
                        <button
                          key={b.box_id}
                          onClick={() => {
                            engine?.select(b.box_id);
                            show(undefined);
                          }}
                        >
                          {b.name}
                        </button>
                      ))}
                    </div>
                  </details>
                )}
                {r.choices?.map((c: string) => (
                  <button key={c} onClick={() => ask(c)}>
                    {c}
                  </button>
                ))}
                {proposal && (
                  <>
                    <div className="line">
                      {Object.entries(proposal.patch?.boxes || {}).map(
                        ([id, b]: any) => (
                          <span key={id}>{b?.name || id}</span>
                        ),
                      )}
                    </div>
                    <details>
                      <summary>{proposal.title} · Inspect changes</summary>
                      <Context value={proposal.patch} />
                    </details>
                    {!viewer &&
                      !/[:@]|^b1\./.test(at) &&
                      (!proposal.status || proposal.status === "ready") && (
                        <div className="line">
                          <button onClick={() => decide("dismiss")}>
                            Dismiss
                          </button>
                          <button
                            className="primary"
                            onClick={() => decide("apply")}
                          >
                            Save to draft
                          </button>
                        </div>
                      )}
                  </>
                )}
              </>
            )}
          </section>
        )}
        {!blank && clock}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            ask(text, conversation && !/^@auto\b/i.test(text));
          }}
        >
          <input
            ref={picker}
            type="file"
            hidden
            onChange={(e) => {
              upload(e.target.files?.[0]);
              e.target.value = "";
            }}
          />
          {!blank && !busy && !turn && <Presence small />}
          <input
            className="question"
            ref={prompt}
            autoFocus={blank}
            aria-label="Ask AUTO"
            value={text}
            onChange={(e) => {
              change(e.target.value);
              sessionStorage.setItem(memoKey + ".message", e.target.value);
            }}
            placeholder={
              conversation
                ? "Message the team or @AUTO…"
                : blank
                  ? "Describe what you want to automate…"
                  : at && graph?.time
                    ? "Ask about " +
                      (box?.name || "this project") +
                      " at " +
                      new Date(graph.time).toLocaleTimeString([], {
                        hour: "2-digit",
                        minute: "2-digit",
                      }) +
                      "…"
                    : "Ask about this " +
                      (selection.row_key ? "row" : box ? "tool" : "project") +
                      "…"
            }
          />
          {conversation && (
            <button type="button" onClick={() => ask(text)}>
              Ask AUTO
            </button>
          )}
          <button
            className="send"
            title="Send"
            disabled={!!busy || !text.trim()}
          >
            <ArrowUp size={18} />
          </button>
          <div className="context">
            {!viewer && !at && (
              <button
                type="button"
                title="Attach file"
                onClick={() => picker.current?.click()}
              >
                <Paperclip size={16} />
                {blank ? "Attach file" : ""}
              </button>
            )}
            {pid && (
              <button
                type="button"
                title="Conversations"
                onClick={() => transcript(!showHistory)}
              >
                <MessageCircle size={15} />
              </button>
            )}
            <span>
              {!blank &&
                [
                  selection.row_key
                    ? "Row " + selection.row_key
                    : box?.name || asset?.name || "Project",
                  at && graph?.time
                    ? new Date(graph.time).toLocaleString()
                    : null,
                ]
                  .filter(Boolean)
                  .join(" · ")}
            </span>
            {setup?.can_connect && !setup.connected && (
              <button type="button" onClick={link} disabled={connecting}>
                {connecting
                  ? "Enter the key in Terminal…"
                  : "Connect OpenRouter"}
              </button>
            )}
            <select
              aria-label="Assistant route"
              value={model}
              onChange={(e) => {
                chosen.current = true;
                reason("");
                localStorage.setItem(
                  "auto.model." + actor + "." + pid,
                  e.target.value,
                );
                choose(e.target.value);
              }}
            >
              <option value="offline">Local tools</option>
              {available.map((m: any) => (
                <option key={m.key} value={m.key}>
                  {m.label} ·{" "}
                  {m.key === "local" ? "On this computer" : "OpenRouter"}
                </option>
              ))}
            </select>
          </div>
        </form>
        {blank && !viewer && (
          <div className="samples">
            <small>Samples</small>
            {examples.map(([slug, name], i) => {
              const Icon = glyphs[i];
              return (
                <button
                  key={slug}
                  onClick={() => create(name, slug).catch(warn)}
                >
                  <Icon size={16} />
                  {name}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </>
  );
}

function Context({ value }: any) {
  if (value == null) return null;
  if (typeof value !== "object") return <span>{String(value)}</span>;
  return (
    <dl>
      {Object.entries(value)
        .filter(([, x]) => x != null)
        .map(([k, x]) => (
          <div key={k}>
            <dt>{/^\d+$/.test(k) ? Number(k) + 1 : k.replaceAll("_", " ")}</dt>
            <dd>
              <Context value={x} />
            </dd>
          </div>
        ))}
    </dl>
  );
}
