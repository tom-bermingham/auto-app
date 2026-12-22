import { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  MessageCircle,
  Paperclip,
  Plus,
  X,
  Waves,
  Car,
  Boxes,
  List,
  Lock,
  Users,
  KeyRound,
} from "lucide-react";
import Papa from "papaparse";
import { api, stream, useResource, warn } from "./hud/client";
import { Presence } from "./Presence";
import { formatProjectTime, localZone } from "./Clock";
import { LiveTurn, Turn, type Live } from "./Chat";

export const examples = [
  ["river-levels", "River levels"],
  ["lease-offers", "Lease offers"],
  ["inventory-check", "Inventory check"],
];
const glyphs = [Waves, Car, Boxes];

function shortTitle(raw: string): string {
  const s = (raw || "New conversation").trim().replace(/\s+/g, " ");
  if (s.length <= 46) return s;
  const cut = s.slice(0, 46);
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
  collaborators,
  onProposalChange,
  jump,
}: any) {
  const prompt = useRef<HTMLTextAreaElement>(null),
    picker = useRef<HTMLInputElement>(null),
    scroller = useRef<HTMLDivElement>(null),
    pinned = useRef(true),
    composing = useRef(false),
    halt = useRef<AbortController | null>(null);

  const threadKey = pid ? `auto.thread.${actor}.${pid}` : "";
  const draftKey = pid ? `auto.draft.${actor}.${pid}` : "";

  const [thread, setThread] = useState(""),
    [localTurn, setLocalTurn] = useState<any>(null),
    [live, setLive] = useState<Live | null>(null),
    [deciding, decideBusy] = useState(false),
    [reading, readFile] = useState(""),
    [panelOpen, setPanelOpen] = useState(false),
    [showList, setShowList] = useState(false),
    [selection, scope] = useState<any>({}),
    [asset, preview] = useState<any>(),
    [drag, drop] = useState(false),
    [text, change] = useState(""),
    [model, choose] = useState("offline"),
    [tick, update] = useState(0),
    [conversation, shared] = useState(false),
    [postNotice, setPostNotice] = useState<any>(null),
    [staleId, setStaleId] = useState("");

  const pathId = useRef(pid);
  const chosen = useRef(false);
  const base = "v2/projects/" + pid;
  const isHistorical =
    !!at && (graph?.branch === "main" || graph?.branch !== at);
  const working = !!live && !live.error;
  const boxes = graph?.boxes || [];

  const setup = useResource("v2/assistant", tick);
  const models = useResource("v2/models")?.models || [];
  const [connecting, connect] = useState(false);
  const available = models.filter(
    (m: any) =>
      m.available &&
      m.key !== "offline" &&
      (setup?.mode === "openrouter"
        ? m.key !== "local" && m.key !== "custom"
        : m.key === "local" && setup?.mode === "local"),
  );
  const remote = available.find((m: any) => m.key === model);

  useEffect(() => {
    const el = prompt.current;
    if (!el) return;
    if (!text) {
      el.style.height = "";
      return;
    }
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 160) + "px";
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

  // Each project keeps its own conversation and unsent text.
  useEffect(() => {
    chosen.current = false;
    if (pid !== pathId.current) {
      const saved = threadKey ? localStorage.getItem(threadKey) || "" : "";
      setThread(saved);
      change(draftKey ? sessionStorage.getItem(draftKey) || "" : "");
      setLocalTurn(null);
      setLive(null);
      setPostNotice(null);
      setStaleId("");
      preview(null);
      scope({});
      setShowList(false);
      setPanelOpen(false);
    }
    pathId.current = pid;
  }, [pid, threadKey, draftKey]);
  useEffect(() => {
    if (!threadKey) return;
    if (thread) localStorage.setItem(threadKey, thread);
    else localStorage.removeItem(threadKey);
  }, [thread, threadKey]);

  const log = useResource(
    pid && thread ? base + "/threads/" + thread : "",
    tick,
    pid && thread && conversation ? 4000 : 0,
  );
  const threads = useResource(
    showList && pid ? base + "/threads" : "",
    tick,
  )?.threads;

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
    const focus = (e: Event) => {
      scope((e as CustomEvent).detail || {});
      prompt.current?.focus();
    };
    window.addEventListener("auto-ask", focus);
    return () => window.removeEventListener("auto-ask", focus);
  }, []);

  const turns: any[] = [...(log?.turns || [])].filter(
    // The live turn is drawn from its own stream until it is saved.
    (t) => t.status !== "running" || t.id !== live?.turn,
  );
  if (localTurn && !turns.some((t) => t.id === localTurn.id))
    turns.push(localTurn);

  // The open file shows what the latest answer decided about each row.
  const verdicts = new Map<string, string>();
  for (const [key, label] of [
    ["included", "Included"],
    ["excluded", "Excluded"],
    ["held", "Held"],
  ])
    for (const id of turns.at(-1)?.response?.[key] || [])
      verdicts.set(String(id), label);

  // The canvas shows the newest change that is still waiting for an answer.
  useEffect(() => {
    if (!onProposalChange) return;
    const latest =
      panelOpen && !showList && !isHistorical
        ? [...turns]
            .reverse()
            .find(
              (t) =>
                t.response?.proposal?.overlay &&
                (t.response.proposal.status || "ready") === "ready",
            )
        : null;
    onProposalChange(latest?.response.proposal.overlay || null);
  }, [log, localTurn, panelOpen, showList, isHistorical]);

  // Follow the answer unless the reader has scrolled up.
  useEffect(() => {
    const el = scroller.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [turns.length, live, postNotice, panelOpen, showList]);

  const blank =
    !pid ||
    (!at &&
      graph?.boxes?.length === 0 &&
      !live &&
      !reading &&
      turns.length === 0 &&
      !thread &&
      !asset);

  async function ensure(name: string) {
    const id = pid || (await create(name));
    pathId.current = id;
    return id;
  }

  async function upload(f?: File) {
    if (!f || reading || at || viewer) return;
    readFile(f.name);
    try {
      const id = await ensure(f.name.replace(/\.[^.]+$/, "") || "Untitled");
      const c = engine?.center() || { x: 0, y: 0 };
      let y = c.y - 54;
      while (
        boxes.some(
          (b: any) =>
            Math.abs(b.pos_x - c.x + 111) < 250 && Math.abs(b.pos_y - y) < 145,
        )
      )
        y += 164;
      const b = await api("projects/" + id + "/boxes", "POST", {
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
      readFile("");
    }
  }

  useEffect(() => {
    const over = (e: DragEvent) => {
      if (e.defaultPrevented || !e.dataTransfer?.types.includes("Files"))
        return;
      e.preventDefault();
      if (!at && !viewer) drop(true);
    };
    const leave = (e: DragEvent) => {
      if (!e.relatedTarget) drop(false);
    };
    const accept = (e: DragEvent) => {
      drop(false);
      if (e.defaultPrevented) return;
      e.preventDefault();
      upload(e.dataTransfer?.files[0]);
    };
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
    const asked = message.trim();
    if (!asked || working) return;
    const show = (patch: Partial<Live>) =>
      setLive((v) => (v ? { ...v, ...patch } : v));
    const abort = (halt.current = new AbortController());
    pinned.current = true;
    setPanelOpen(true);
    setShowList(false);
    setLive({ message: asked, steps: [], text: "" });
    change((v) => (v.trim() === asked ? "" : v));
    if (draftKey) sessionStorage.removeItem(draftKey);
    const hear = (e: any) => {
      if (abort.signal.aborted) return;
      setLive(
        (v) =>
          v &&
          (e.type === "turn"
            ? { ...v, turn: e.id }
            : e.type === "step"
              ? { ...v, steps: [...v.steps, e] }
              : e.type === "delta"
                ? { ...v, text: v.text + e.text }
                : e.type === "reset"
                  ? { ...v, text: "" }
                  : v),
      );
    };
    try {
      const id = await ensure(asked.slice(0, 46));
      const p = "v2/projects/" + id;
      const tid =
        thread ||
        (
          await api(p + "/threads", "POST", {
            subject: shortTitle(asked),
            branch: graph?.branch || "main",
          })
        ).id;
      if (pathId.current !== id) return;
      setThread(tid);
      const moment = at && /[:@]|^b1\./.test(at);
      const request: any = {
        message: asked,
        at: moment && graph?.cursor ? graph.cursor : at || "main",
        time: moment ? graph?.time : undefined,
        selection: { ...selection, view: activeView || undefined },
        model: human ? "offline" : model,
        kind: human ? "human" : undefined,
        zone: localZone(),
      };
      const route = p + "/threads/" + tid + "/messages";
      let result = await stream(route, request, hear, abort.signal);
      if (result.status === "confirmation_required") {
        const answer = await new Promise<string>((resolve) =>
          show({ permit: { ...result, resolve } }),
        );
        if (answer === "cancel" || pathId.current !== id) {
          setLive(null);
          change((v) => v || asked);
          return;
        }
        show({ permit: undefined });
        result = await stream(
          route,
          {
            ...request,
            confirm_egress: true,
            egress_digest: result.egress_digest,
            allow_for_project: answer === "project",
          },
          hear,
          abort.signal,
        );
        if (result.status === "confirmation_required")
          throw Error("The project changed while you were deciding. Try again.");
      }
      if (pathId.current !== id || abort.signal.aborted) return;
      setLocalTurn(result);
      setStaleId("");
      setLive(null);
      update((t) => t + 1);
    } catch (err) {
      if (abort.signal.aborted) return;
      show({
        permit: undefined,
        error: err instanceof Error ? err.message : String(err),
      });
      update((t) => t + 1);
    }
  }

  function stop() {
    const id = live?.turn;
    halt.current?.abort();
    setLive(null);
    if (id)
      api(base + "/turns/" + id + "/cancel", "POST", {})
        .catch(() => {})
        .finally(() => update((t) => t + 1));
  }

  async function decide(proposal: any, turnId: string, op: string) {
    decideBusy(true);
    try {
      const d = await api(
        base +
          "/proposals/" +
          proposal.id +
          (op === "dismiss" ? "/dismiss" : "/apply"),
        "POST",
        op === "dismiss"
          ? {}
          : {
              digest: proposal.digest,
              expected_head: proposal.expected_head,
              mode: op,
            },
      );
      setStaleId("");
      setLocalTurn(null);
      onProposalChange?.(null);
      update((t) => t + 1);
      if (op === "apply") {
        setPostNotice({
          turnId,
          notice: d.notice,
          runBox: d.run_box || proposal.run_box,
        });
        await refresh();
      } else if (op === "draft" && d.cursor) {
        go(d.branch);
        warn("Draft saved. Use Review draft to compare your changes.");
      }
    } catch (err: any) {
      if (String(err?.message || "").includes("base or evidence changed"))
        setStaleId(proposal.id);
      else warn(err);
    } finally {
      decideBusy(false);
    }
  }

  const fresh = () => {
    setThread("");
    setLocalTurn(null);
    setLive(null);
    setPostNotice(null);
    setShowList(false);
    setPanelOpen(false);
    prompt.current?.focus();
  };
  const submit = () => ask(text, conversation && !/^@auto\b/i.test(text));
  const showConversation =
    !blank && panelOpen && (showList || turns.length > 0 || !!live);
  const chip = selection.row_key
    ? "Row " + selection.row_key
    : boxes.find((b: any) => b.id === selection.box_id)?.name || "";
  const moment = graph?.time_ms || graph?.recorded_at_ms;

  return (
    <>
      {drag && (
        <div className="dragShade">
          <Presence />
          Drop a file to use it here
        </div>
      )}
      {asset && (
        <section
          className={
            "sampleSheet panel" + (boxes.length === 1 ? " isolated" : "")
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
                    {verdicts.size > 0 && <th>Result</th>}
                  </tr>
                </thead>
                <tbody>
                  {asset.rows.data.slice(1).map((row: string[], i: number) => (
                    <tr
                      key={i}
                      data-disposition={verdicts.get(row[0])}
                      className={selection.row_key === row[0] ? "chosen" : ""}
                      onClick={() => {
                        scope({ box_id: asset.id, row_key: row[0] });
                        prompt.current?.focus();
                      }}
                    >
                      {row.map((cell, j) => (
                        <td key={j}>{cell}</td>
                      ))}
                      {verdicts.size > 0 && <td>{verdicts.get(row[0])}</td>}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="note">Saved. Say what should happen next.</p>
          )}
          {asset.rows?.data?.length > 1 && (
            <small>
              Pick a row to ask about it.
              <button
                onClick={() =>
                  window.dispatchEvent(
                    new CustomEvent("auto-lens", {
                      detail: { box: asset.id, file: asset.name, filter: true },
                    }),
                  )
                }
              >
                Filter rows
              </button>
            </small>
          )}
        </section>
      )}
      <div className={"ask " + (blank ? "start" : "working")}>
        {blank && (
          <>
            <Presence />
            <h1>What should happen here?</h1>
          </>
        )}
        {showConversation && (
          <section
            className="chat"
            aria-live="polite"
            aria-label="Conversation"
          >
            <header>
              <span>
                {showList ? "Conversations" : shortTitle(log?.subject || "")}
              </span>
              {!showList &&
                log?.owner === actor &&
                (collaborators || conversation) && (
                <button
                  title={
                    conversation
                      ? "Shared with the project. Make it private"
                      : "Only you can see this. Share it with the project"
                  }
                  onClick={() =>
                    api(base + "/threads/" + thread + "/visibility", "PUT", {
                      visibility: conversation ? "private" : "project",
                    })
                      .then(() => {
                        update((t) => t + 1);
                        warn(
                          conversation
                            ? "Only you can see this conversation"
                            : "Everyone in this project can see this conversation",
                        );
                      })
                      .catch(warn)
                  }
                >
                  {conversation ? <Users size={14} /> : <Lock size={14} />}
                </button>
              )}
              <button title="New conversation" onClick={fresh}>
                <Plus size={15} />
              </button>
              <button
                title="Conversations"
                className={showList ? "active" : ""}
                onClick={() => setShowList(!showList)}
              >
                <List size={15} />
              </button>
              <button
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
                {threads?.map((t: any) => (
                  <button
                    key={t.id}
                    className={
                      "thread-item" + (thread === t.id ? " active" : "")
                    }
                    onClick={() => {
                      setThread(t.id);
                      setLocalTurn(null);
                      setLive(null);
                      setShowList(false);
                    }}
                  >
                    <span>{shortTitle(t.subject)}</span>
                    {t.visibility === "project" && <Users size={13} />}
                  </button>
                ))}
                {threads && !threads.length && (
                  <p className="quiet">No conversations yet.</p>
                )}
              </div>
            ) : (
              <div
                className="chat-body"
                ref={scroller}
                onScroll={(e) => {
                  const el = e.currentTarget;
                  pinned.current =
                    el.scrollHeight - el.scrollTop - el.clientHeight < 40;
                }}
              >
                {turns.map((t: any, i: number) => (
                  <Turn
                    key={t.id}
                    turn={t}
                    mine={t.actor === actor}
                    boxes={boxes}
                    jump={jump}
                    ask={ask}
                    decide={decide}
                    busy={deciding || working}
                    canEdit={!viewer && !isHistorical}
                    stale={staleId === t.response?.proposal?.id && !!staleId}
                    notice={postNotice?.turnId === t.id ? postNotice : null}
                    run={(id: string) => engine?.run(id)}
                    last={!live && i === turns.length - 1}
                  />
                ))}
                {live && (
                  <LiveTurn
                    live={live}
                    boxes={boxes}
                    jump={jump}
                    stop={stop}
                    retry={() => ask(live.message)}
                  />
                )}
              </div>
            )}
          </section>
        )}
        {!blank && clock}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            submit();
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
          <div className="ask-row">
            {!viewer && !at && (
              <button
                type="button"
                className="icon"
                title="Attach file"
                disabled={!!reading}
                onClick={() => picker.current?.click()}
              >
                <Paperclip size={17} />
              </button>
            )}
            {chip && !blank && (
              <div className="chip">
                <span>{chip}</span>
                <button
                  type="button"
                  title={"Ask about the whole project instead of " + chip}
                  onClick={() => {
                    scope({});
                    prompt.current?.focus();
                  }}
                >
                  <X size={12} />
                </button>
              </div>
            )}
            <textarea
              className="question"
              ref={prompt}
              rows={1}
              autoFocus={blank}
              aria-label="Ask AUTO"
              value={text}
              onCompositionStart={() => (composing.current = true)}
              onCompositionEnd={() => (composing.current = false)}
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
                  submit();
                }
              }}
              placeholder={
                reading
                  ? "Reading " + reading + "…"
                  : conversation
                    ? "Message the team, or start with @AUTO"
                    : blank
                      ? "Describe what you want to automate"
                      : isHistorical && moment
                        ? "Ask about " +
                          formatProjectTime(moment, localZone(), {
                            seconds: false,
                            includeZone: false,
                          })
                        : chip
                          ? "Ask or change something"
                          : "Ask anything, or describe a change"
              }
            />
            {pid && !blank && (
              <button
                type="button"
                className={"icon" + (showConversation ? " active" : "")}
                title={showConversation ? "Hide conversation" : "Conversations"}
                onClick={() => {
                  if (showConversation) {
                    setPanelOpen(false);
                  } else {
                    setPanelOpen(true);
                    setShowList(!turns.length);
                  }
                }}
              >
                <MessageCircle size={17} />
              </button>
            )}
            {setup?.can_connect && !setup.connected && (
              <button
                type="button"
                className="connect"
                onClick={link}
                disabled={connecting}
              >
                <KeyRound size={14} />
                {connecting ? "Enter the key in Terminal" : "Connect AI"}
              </button>
            )}
            <select
              aria-label="Assistant route"
              title={
                remote
                  ? `${remote.label} · ${remote.location}`
                  : "Fixed lookups on this computer. No AI."
              }
              value={model}
              onChange={(e) => {
                chosen.current = true;
                localStorage.setItem(
                  "auto.model." + actor + "." + pid,
                  e.target.value,
                );
                choose(e.target.value);
              }}
            >
              {available.map((m: any) => (
                <option key={m.key} value={m.key}>
                  {m.label}
                </option>
              ))}
              <option value="offline">Basic lookup (no AI)</option>
            </select>
            {conversation && (
              <button type="button" onClick={() => ask(text)}>
                Ask AUTO
              </button>
            )}
            <button
              className="send"
              title="Send"
              disabled={working || !text.trim()}
            >
              <ArrowUp size={18} />
            </button>
          </div>
        </form>
        {blank && !viewer && (
          <div className="samples">
            <small>Try a sample</small>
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
