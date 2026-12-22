import { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  MessageCircle,
  Paperclip,
  ChevronDown,
  Plus,
  X,
  LoaderCircle,
  Play,
  Ellipsis,
  RefreshCw,
  Waves,
  Car,
  Boxes,
} from "lucide-react";
import Papa from "papaparse";
import { api, useResource, warn } from "./hud/client";
import { Presence } from "./Presence";
import { formatProjectTime, projectZone } from "./Clock";

export const examples = [
  ["river-levels", "River levels"],
  ["lease-offers", "Lease offers"],
  ["inventory-check", "Inventory check"],
];
const glyphs = [Waves, Car, Boxes];

const categoryLabels: Record<string, string> = {
  project_structure: "Project tools and connections",
  brief: "Project brief",
  file_schemas: "File shapes and field names",
  sample_rows: "Sample rows from selected table",
  excerpt: "Selected excerpt",
  question: "Your question",
};

function shortTitle(raw: string): string {
  const s = (raw || "New conversation").trim().replace(/\s+/g, " ");
  if (s.length <= 38) return s;
  const cut = s.slice(0, 38);
  const space = cut.lastIndexOf(" ");
  return (space > 18 ? cut.slice(0, space) : cut).trim() + "…";
}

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
  onProposalChange,
}: any) {
  const prompt = useRef<HTMLTextAreaElement>(null),
    picker = useRef<HTMLInputElement>(null),
    scrollRef = useRef<HTMLDivElement>(null),
    composing = useRef(false);

  const threadKey = pid ? `auto.thread.${actor}.${pid}` : "";
  const draftKey = pid ? `auto.draft.${actor}.${pid}` : "";

  const [thread, setThread] = useState(""),
    [localTurn, setLocalTurn] = useState<any>(null),
    [busy, setBusy] = useState(""),
    [panelOpen, setPanelOpen] = useState(true),
    [showList, setShowList] = useState(false),
    [selection, scope] = useState<any>({}),
    [asset, preview] = useState<any>(),
    [drag, drop] = useState(false),
    [text, change] = useState(""),
    [model, choose] = useState("offline"),
    [tick, update] = useState(0),
    [effort, reason] = useState(""),
    [conversation, shared] = useState(false),
    [postNotice, setPostNotice] = useState<{
      turnId: string;
      notice: string;
      runBox?: { id: string; name: string };
    } | null>(null),
    [staleId, setStaleId] = useState("");

  const currentMessage = useRef("");
  const active = useRef(at);
  active.current = at;
  const pathId = useRef(pid);
  const chosen = useRef(false);
  const hosted = model !== "local" && model !== "offline";
  const base = "v2/projects/" + pid;
  const zone = projectZone(graph);
  const isHistorical = !!at && (graph?.branch === "main" || graph?.branch !== at);

  const setup = useResource("v2/assistant", tick);
  const models = useResource("v2/models", tick)?.models || [];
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

  // Auto-grow multiline textarea cleanly.
  useEffect(() => {
    const el = prompt.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 140) + "px";
  }, [text]);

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

  // Load persisted thread & unsent text per user and project (survives reload & time scrubbing).
  useEffect(() => {
    chosen.current = false;
    if (pid !== pathId.current) {
      const savedThread = threadKey ? localStorage.getItem(threadKey) || "" : "";
      const savedDraft = draftKey ? sessionStorage.getItem(draftKey) || "" : "";
      setThread(savedThread);
      change(savedDraft);
      setLocalTurn(null);
      setPostNotice(null);
      setStaleId("");
      preview(null);
      scope({});
      setShowList(false);
      setPanelOpen(!!savedThread);
    }
    pathId.current = pid;
  }, [pid, threadKey, draftKey]);

  useEffect(() => {
    if (threadKey) {
      if (thread) localStorage.setItem(threadKey, thread);
      else localStorage.removeItem(threadKey);
    }
  }, [thread, threadKey]);

  const log = useResource(
    pid && thread ? base + "/threads/" + thread : "",
    tick,
    pid && thread && conversation ? 4000 : 0,
  );
  const threads = useResource(
    showList && pid ? base + "/threads" : "",
    tick,
  );

  useEffect(() => {
    if (log) shared(log.visibility === "project");
    else if (!thread) shared(false);
  }, [log?.visibility, thread]);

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
    if (box) {
      scope({ box_id: box.id });
      preview(null);
    } else scope(asset ? { box_id: asset.id } : {});
  }, [box?.id]);

  useEffect(() => {
    const askEvt = (e: Event) => {
      scope((e as CustomEvent).detail || {});
      prompt.current?.focus();
    };
    window.addEventListener("auto-ask", askEvt);
    return () => window.removeEventListener("auto-ask", askEvt);
  }, []);

  // Build ordered turns from server thread + any optimistic local turn.
  const turns: any[] = (() => {
    const list: any[] = log?.turns ? [...log.turns] : [];
    if (localTurn && !list.some((t) => t.id === localTurn.id)) {
      list.push(localTurn);
    }
    return list;
  })();

  // Keep canvas proposal overlay synced with the latest ready proposal in the active conversation.
  useEffect(() => {
    if (!onProposalChange) return;
    if (!panelOpen || showList || isHistorical) {
      onProposalChange(null);
      return;
    }
    const latestReady = [...turns]
      .reverse()
      .find(
        (t) =>
          t.response?.proposal?.overlay &&
          (!t.response.proposal.status ||
            t.response.proposal.status === "ready"),
      );
    onProposalChange(latestReady ? latestReady.response.proposal.overlay : null);
  }, [turns.length, log, localTurn, panelOpen, showList, isHistorical]);

  // Auto-scroll transcript to bottom when turns or busy state change.
  useEffect(() => {
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [turns.length, busy, postNotice]);

  const blank =
    !pid ||
    (!at &&
      graph?.boxes?.length === 0 &&
      !busy &&
      turns.length === 0 &&
      !thread &&
      !asset);

  async function ensure(name: string) {
    const id = pid || (await create(name));
    pathId.current = id;
    return id;
  }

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

  async function upload(f?: File) {
    if (!f || busy || at || viewer) return;
    setBusy("Reading " + f.name + "…");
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
      setBusy("");
    }
  }

  useEffect(() => {
    function over(e: DragEvent) {
      if (e.defaultPrevented || !e.dataTransfer?.types.includes("Files")) return;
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
    const trimmed = message.trim();
    if (!trimmed || busy) return;
    const remote = available.find((m: any) => m.key === model);
    const context = { ...selection, view: activeView || undefined };
    setPanelOpen(true);
    setShowList(false);
    setBusy(
      "Reading " + (box?.name || graph?.project.name || "project") + "…",
    );
    currentMessage.current = trimmed;
    try {
      const id = await ensure(trimmed.slice(0, 46));
      const p = "v2/projects/" + id;
      const tid =
        thread ||
        (
          await api(p + "/threads", "POST", {
            subject: shortTitle(trimmed),
            branch: graph?.branch || "main",
          })
        ).id;
      if (pathId.current !== id) return;
      setThread(tid);
      setBusy(
        remote
          ? "Waiting for " + remote.label + "…"
          : "Checking the project…",
      );
      const request: any = {
        message: trimmed,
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
        const decision = await new Promise<"cancel" | "once" | "project">(
          (resolve) => grant({ ...result, resolve }),
        );
        grant(null);
        if (decision === "cancel" || pathId.current !== id) return;
        setBusy("Waiting for " + (remote?.label || "OpenRouter") + "…");
        result = await api(route, "POST", {
          ...request,
          confirm_egress: true,
          egress_digest: result.egress_digest,
          allow_for_project: decision === "project",
        });
      }
      if (pathId.current === id) {
        if (result.status === "confirmation_required")
          throw Error(
            "The project changed. Ask again to check the updated information.",
          );
        if (draftKey) sessionStorage.removeItem(draftKey);
        setLocalTurn(result);
        setStaleId("");
        change((v) => (v.trim() === trimmed ? "" : v));
        update((t) => t + 1);
      }
    } catch (err) {
      warn(err);
    } finally {
      setBusy("");
    }
  }

  async function decide(
    proposal: any,
    turnId: string,
    op: "apply" | "draft" | "dismiss",
  ) {
    setBusy(
      op === "apply"
        ? "Applying changes…"
        : op === "draft"
          ? "Saving draft…"
          : "Discarding…",
    );
    try {
      const endpoint =
        base +
        "/proposals/" +
        proposal.id +
        "/" +
        (op === "dismiss" ? "dismiss" : "apply");
      const body =
        op === "dismiss"
          ? {}
          : {
              digest: proposal.digest,
              expected_head: proposal.expected_head,
              mode: op === "apply" ? "apply" : "draft",
            };
      const d = await api(endpoint, "POST", body);
      setStaleId("");
      setLocalTurn(null);
      update((t) => t + 1);
      if (op === "apply") {
        onProposalChange?.(null);
        setPostNotice({
          turnId,
          notice: d.notice || "Change saved.",
          runBox: d.run_box || proposal.run_box,
        });
        await refresh();
      } else if (op === "draft" && d.cursor) {
        onProposalChange?.(null);
        go(d.branch);
        warn("Draft saved. Use Review draft to compare your changes.");
      } else if (op === "dismiss") {
        onProposalChange?.(null);
      }
    } catch (err: any) {
      if (
        String(err?.message || "").includes("base or evidence changed") ||
        err?.code === "proposal_stale"
      ) {
        setStaleId(proposal.id);
      }
      warn(err);
    } finally {
      setBusy("");
    }
  }

  async function refreshProposal(proposal: any, originalMessage: string) {
    setStaleId("");
    await ask(originalMessage);
  }

  const activeModelObj = available.find((m: any) => m.key === model);
  const showConversation =
    !blank && panelOpen && (showList || turns.length > 0 || !!busy);

  return (
    <>
      {permit && (
        <div className="shade">
          <section
            className="panel dialog"
            role="dialog"
            aria-label="Send to external assistant"
          >
            <h2>Send to {permit.route?.label || "OpenRouter"}?</h2>
            <p>
              <strong>{permit.route?.location || "OpenRouter"}</strong> will
              receive the following categories from this project:
            </p>
            <ul className="consent-list">
              {(permit.categories || ["project_structure", "question"]).map(
                (c: string) => (
                  <li key={c}>{categoryLabels[c] || c.replaceAll("_", " ")}</li>
                ),
              )}
            </ul>
            <details className="consent-details">
              <summary>Inspect exact details</summary>
              <div className="consent">
                <Context value={permit.scope} />
              </div>
            </details>
            <footer className="project-actions">
              <button onClick={() => permit.resolve("cancel")}>Cancel</button>
              <button onClick={() => permit.resolve("once")}>Just once</button>
              <button
                className="primary"
                onClick={() => permit.resolve("project")}
              >
                Allow for this project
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
          {asset.rows?.data?.length > 1 ? (
            <div className="grid">
              <table>
                <thead>
                  <tr>
                    {asset.rows.data[0].map((h: string, i: number) => (
                      <th key={i}>{h}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {asset.rows.data.slice(1).map((row: string[], i: number) => (
                    <tr
                      key={i}
                      className={
                        selection.row_key === row[0] ? "selected" : ""
                      }
                      onClick={() => {
                        scope({ box_id: asset.id, row_key: row[0] });
                        prompt.current?.focus();
                      }}
                    >
                      {row.map((cell, j) => (
                        <td key={j}>{cell}</td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="note">
              Saved in this project. Describe what should happen next.
            </p>
          )}
          <small>
            Click a row to ask about it, or describe the rule you need.
            {asset.rows?.data?.length > 1 && (
              <button
                onClick={() => {
                  window.dispatchEvent(
                    new CustomEvent("auto-lens", {
                      detail: { box: asset.id, file: asset.name, filter: true },
                    }),
                  );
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
        {showConversation && (
          <section
            className="answer panel conversation"
            aria-live="polite"
            aria-label="Conversation"
          >
            <header className="conv-head">
              {showList ? (
                <>
                  <h2>Conversations</h2>
                  <button
                    className="conv-new"
                    onClick={() => {
                      setThread("");
                      setLocalTurn(null);
                      setPostNotice(null);
                      setShowList(false);
                      setPanelOpen(false);
                      prompt.current?.focus();
                    }}
                  >
                    <Plus size={14} />
                    New conversation
                  </button>
                </>
              ) : (
                <>
                  <button
                    className="conv-title"
                    onClick={() => setShowList(true)}
                    title="Switch conversation"
                  >
                    <MessageCircle size={14} />
                    <span>
                      {shortTitle(
                        log?.subject || turns[0]?.message || "Conversation",
                      )}
                    </span>
                    <ChevronDown size={13} />
                  </button>
                  {log && log.owner === actor && (
                    <details className="conv-menu">
                      <summary title="Conversation options">
                        <Ellipsis size={15} />
                      </summary>
                      <div className="conv-menu-pop">
                        <button
                          onClick={() => {
                            if (
                              confirm(
                                log.visibility === "project"
                                  ? "Make this conversation private?"
                                  : "Share this conversation with everyone in the project?",
                              )
                            )
                              api(
                                base + "/threads/" + thread + "/visibility",
                                "PUT",
                                {
                                  visibility:
                                    log.visibility === "project"
                                      ? "private"
                                      : "project",
                                },
                              )
                                .then(() => update((t) => t + 1))
                                .catch(warn);
                          }}
                        >
                          {log.visibility === "project"
                            ? "Make private"
                            : "Share with project"}
                        </button>
                      </div>
                    </details>
                  )}
                </>
              )}
              <button
                className="conv-close"
                title="Close conversation"
                onClick={() => {
                  setShowList(false);
                  setPanelOpen(false);
                }}
              >
                <X size={15} />
              </button>
            </header>

            {showList ? (
              <div className="thread-list">
                {threads?.threads?.length ? (
                  threads.threads.map((t: any) => (
                    <button
                      key={t.id}
                      className={
                        "thread-item" + (thread === t.id ? " active" : "")
                      }
                      onClick={() => {
                        setThread(t.id);
                        setLocalTurn(null);
                        setShowList(false);
                        setPanelOpen(true);
                      }}
                    >
                      <span>{shortTitle(t.subject)}</span>
                      <small>
                        {t.visibility === "project" ? "Shared" : "Private"}
                      </small>
                    </button>
                  ))
                ) : (
                  <p className="note">No conversations yet.</p>
                )}
              </div>
            ) : (
              <div className="conv-body" ref={scrollRef}>
                {turns.map((t: any) => {
                  const r = t.response;
                  const prop = r?.proposal;
                  const prev = prop?.preview;
                  const isReady =
                    prop && (!prop.status || prop.status === "ready");
                  const isStale =
                    prop && (staleId === prop.id || prop.status === "expired");
                  const notice =
                    postNotice?.turnId === t.id ? postNotice : null;
                  return (
                    <article className="turn" key={t.id}>
                      <div className="msg-user">
                        <span className="msg-who">
                          {t.actor === actor ? "You" : t.actor}
                        </span>
                        <p className="msg-text">{t.message}</p>
                      </div>
                      {r && (
                        <div className="msg-reply">
                          <p className="reply">{r.text}</p>
                          {prev?.example && (
                            <div className="verified-example">
                              <strong>{prev.example}</strong>
                              {prev.affected_files?.length > 0 && (
                                <small>
                                  Updates {prev.affected_files.join(", ")} on
                                  next publication
                                </small>
                              )}
                            </div>
                          )}
                          {prev?.missing_evidence && prev.note && (
                            <p className="note">{prev.note}</p>
                          )}
                          {prev?.breaking_changes?.length > 0 && (
                            <div className="breaking-note">
                              {prev.breaking_changes.map(
                                (b: string, i: number) => (
                                  <p key={i}>{b}</p>
                                ),
                              )}
                            </div>
                          )}
                          {r.choices?.length > 0 && (
                            <div className="line">
                              {r.choices.map((c: string) => (
                                <button key={c} onClick={() => ask(c)}>
                                  {c}
                                </button>
                              ))}
                            </div>
                          )}
                          {prop && (
                            <div className="proposal-card">
                              <details>
                                <summary>
                                  {prop.title || "Proposed change"} · Inspect
                                  details
                                </summary>
                                <Context value={prop.patch} />
                              </details>
                              {isReady && !viewer && !isHistorical && (
                                <div className="line proposal-actions">
                                  <button
                                    className="primary"
                                    disabled={!!busy}
                                    onClick={() => decide(prop, t.id, "apply")}
                                  >
                                    Apply changes
                                  </button>
                                  <button
                                    disabled={!!busy}
                                    onClick={() =>
                                      decide(prop, t.id, "dismiss")
                                    }
                                  >
                                    Discard
                                  </button>
                                  <button
                                    className="subtle"
                                    disabled={!!busy}
                                    onClick={() => decide(prop, t.id, "draft")}
                                  >
                                    Save as draft
                                  </button>
                                </div>
                              )}
                              {isStale && (
                                <div className="line">
                                  <span className="note">
                                    Project changed since this preview.
                                  </span>
                                  <button
                                    onClick={() =>
                                      refreshProposal(prop, t.message)
                                    }
                                  >
                                    <RefreshCw size={13} />
                                    Refresh preview
                                  </button>
                                </div>
                              )}
                              {prop.status === "applied" && (
                                <div className="applied-bar">
                                  <span className="status-tag applied">
                                    Applied
                                  </span>
                                  {notice && (
                                    <>
                                      <span>{notice.notice}</span>
                                      {notice.runBox && !viewer && !at && (
                                        <button
                                          className="primary"
                                          onClick={() =>
                                            engine?.run(notice.runBox!.id)
                                          }
                                        >
                                          <Play size={12} />
                                          Run {notice.runBox.name}
                                        </button>
                                      )}
                                    </>
                                  )}
                                </div>
                              )}
                              {prop.status === "dismissed" && (
                                <span className="status-tag">Discarded</span>
                              )}
                            </div>
                          )}
                        </div>
                      )}
                    </article>
                  );
                })}
                {busy && (
                  <div className="progress-row">
                    <LoaderCircle className="busy" size={15} />
                    <span>{busy}</span>
                    {elapsed > 0 && <small>{elapsed}s</small>}
                    {thread &&
                      !busy.startsWith("Applying") &&
                      !busy.startsWith("Discarding") && (
                        <button onClick={cancel}>Cancel</button>
                      )}
                  </div>
                )}
              </div>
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
          {!blank && <Presence small />}
          <textarea
            className="question"
            ref={prompt}
            rows={1}
            autoFocus={blank}
            aria-label="Ask AUTO"
            value={text}
            onCompositionStart={() => {
              composing.current = true;
            }}
            onCompositionEnd={() => {
              composing.current = false;
            }}
            onChange={(e) => {
              change(e.target.value);
              if (draftKey) sessionStorage.setItem(draftKey, e.target.value);
            }}
            onKeyDown={(e) => {
              if (
                e.key === "Enter" &&
                !e.shiftKey &&
                !composing.current &&
                !e.nativeEvent.isComposing
              ) {
                e.preventDefault();
                ask(text, conversation && !/^@auto\b/i.test(text));
              }
            }}
            placeholder={
              conversation
                ? "Message the team or @AUTO…"
                : blank
                  ? "Describe what you want to automate…"
                  : at && (graph?.time_ms || graph?.recorded_at_ms)
                    ? "Ask about " +
                      (box?.name || "this project") +
                      " at " +
                      formatProjectTime(
                        graph.time_ms || graph.recorded_at_ms,
                        zone,
                        { seconds: false },
                      ) +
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
                onClick={() => {
                  if (!panelOpen) {
                    setPanelOpen(true);
                    setShowList(!thread);
                  } else {
                    setShowList((v) => !v);
                  }
                }}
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
                  at && (graph?.time_ms || graph?.recorded_at_ms)
                    ? formatProjectTime(
                        graph.time_ms || graph.recorded_at_ms,
                        zone,
                        { includeDate: true, seconds: true },
                      )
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
              title={
                activeModelObj
                  ? `${activeModelObj.label} (${activeModelObj.location})`
                  : "Local tools (On this machine)"
              }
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
                  {m.label}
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
  if (!value || typeof value !== "object")
    return <span>{String(value ?? "")}</span>;
  return (
    <dl>
      {Object.entries(value).map(([k, v]) => (
        <div key={k}>
          <dt>{/^\d+$/.test(k) ? Number(k) + 1 : k.replaceAll("_", " ")}</dt>
          <dd>
            <Context value={v} />
          </dd>
        </div>
      ))}
    </dl>
  );
}
