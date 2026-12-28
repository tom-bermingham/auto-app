import { useEffect, useRef, useState } from "react";
import { ApiError, api, postAssistantMessage } from "../api/client";
import type { Proposal, ThreadMessage } from "../api/types";
import { proposalPlainLanguage } from "./display";

type ChatItem =
  | { kind: "message"; message: ThreadMessage }
  | { kind: "proposal"; proposal: Proposal; applied?: boolean; stale?: boolean; error?: string };

export function Assistant({
  projectId,
  onClose,
  onApplied,
}: {
  projectId: string;
  onClose: () => void;
  onApplied?: () => void | Promise<void>;
}) {
  const [items, setItems] = useState<ChatItem[]>([]);
  const [threadId, setThreadId] = useState("");
  const [draft, setDraft] = useState("");
  const [streaming, setStreaming] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [applyingId, setApplyingId] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const abort = useRef<AbortController | null>(null);
  const seenProposals = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (!projectId) return;
    let cancelled = false;
    setError("");
    seenProposals.current = new Set();
    (async () => {
      try {
        const threads = await api.threads(projectId);
        let tid = threads[0]?.id;
        if (!tid) {
          const t = await api.createThread(projectId, "Ask");
          tid = t.id;
        }
        if (cancelled) return;
        setThreadId(tid);
        const detail = await api.thread(projectId, tid);
        if (!cancelled) {
          setItems(detail.messages.map((m) => ({ kind: "message", message: m })));
        }
      } catch (e) {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      }
    })();
    return () => {
      cancelled = true;
      abort.current?.abort();
    };
  }, [projectId]);

  useEffect(() => {
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
  }, [items, streaming, error]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const pushProposal = (proposal: Proposal) => {
    if (!proposal?.id || seenProposals.current.has(proposal.id)) return;
    seenProposals.current.add(proposal.id);
    setItems((prev) => [
      ...prev,
      {
        kind: "proposal",
        proposal,
        applied: proposal.status === "applied",
      },
    ]);
  };

  const apply = async (proposal: Proposal) => {
    if (applyingId || proposal.status === "applied") return;
    setApplyingId(proposal.id);
    try {
      const updated = await api.applyProposal(projectId, proposal.id);
      setItems((prev) =>
        prev.map((it) =>
          it.kind === "proposal" && it.proposal.id === proposal.id
            ? { ...it, proposal: updated, applied: true, stale: false, error: undefined }
            : it,
        ),
      );
      await onApplied?.();
    } catch (e) {
      const stale =
        e instanceof ApiError &&
        (e.status === 409 || e.code === "proposal_stale" || /stale/i.test(e.message));
      setItems((prev) =>
        prev.map((it) =>
          it.kind === "proposal" && it.proposal.id === proposal.id
            ? {
                ...it,
                stale,
                error: stale
                  ? "This proposal is no longer current"
                  : e instanceof Error
                    ? e.message
                    : String(e),
              }
            : it,
        ),
      );
    } finally {
      setApplyingId("");
    }
  };

  const send = async () => {
    const text = draft.trim();
    if (!text || !threadId || busy) return;
    setDraft("");
    setError("");
    setBusy(true);
    setStreaming("");
    const userMsg: ThreadMessage = {
      id: `local-${Date.now()}`,
      thread_id: threadId,
      role: "user",
      content: text,
      created_at_ms: Date.now(),
    };
    setItems((m) => [...m, { kind: "message", message: userMsg }]);
    abort.current?.abort();
    abort.current = new AbortController();
    let acc = "";
    try {
      await postAssistantMessage(
        projectId,
        threadId,
        text,
        (frame) => {
          if (frame.type === "delta") {
            acc += frame.text;
            setStreaming(acc);
          } else if (frame.type === "proposal") {
            pushProposal(frame.proposal);
          } else if (frame.type === "done") {
            setStreaming("");
            setItems((m) => [
              ...m,
              {
                kind: "message",
                message: {
                  id: frame.id,
                  thread_id: threadId,
                  role: "assistant",
                  content: frame.content || acc,
                  created_at_ms: Date.now(),
                },
              },
            ]);
            if (frame.proposal) pushProposal(frame.proposal);
          } else if (frame.type === "error") {
            setError(frame.message);
            setStreaming("");
          }
        },
        "openrouter/auto",
        abort.current.signal,
      );
    } catch (e) {
      if ((e as Error).name !== "AbortError") {
        setError(e instanceof Error ? e.message : String(e));
        setStreaming("");
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="side-sheet-body" aria-label="Assistant">
      <div className="side-sheet-head">
        <div>
          <span className="side-sheet-kicker">Conversation</span>
          <h2>Ask</h2>
        </div>
        <button type="button" className="sheet-close" onClick={onClose}>
          Close
        </button>
      </div>
      <div className="assistant-thread" ref={scroller}>
        {!items.length && !streaming && !error && (
          <div className="assistant-empty">
            Ask about this project’s instruments and publications.
          </div>
        )}
        {items.map((it) => {
          if (it.kind === "message") {
            const m = it.message;
            return (
              <div
                key={m.id}
                className={`bubble ${m.role === "user" ? "user" : "assistant"}`}
              >
                <span className="role">{m.role === "user" ? "You" : "AUTO"}</span>
                <div className="bubble-text">{m.content}</div>
              </div>
            );
          }
          const summary = proposalPlainLanguage(it.proposal.kind, it.proposal.payload || {});
          return (
            <div
              key={`proposal-${it.proposal.id}`}
              className={`proposal-card${it.applied ? " is-applied" : ""}${it.stale ? " is-stale" : ""}`}
            >
              <span className="role">Proposal</span>
              <p className="proposal-summary">{summary}</p>
              {it.error && <p className="proposal-error">{it.error}</p>}
              {it.applied ? (
                <span className="proposal-status">Applied</span>
              ) : it.stale ? (
                <span className="proposal-status is-stale">No longer current</span>
              ) : (
                <button
                  type="button"
                  className="proposal-apply"
                  disabled={applyingId === it.proposal.id}
                  onClick={() => void apply(it.proposal)}
                >
                  {applyingId === it.proposal.id ? "Applying…" : "Apply"}
                </button>
              )}
            </div>
          );
        })}
        {streaming && (
          <div className="bubble assistant">
            <span className="role">AUTO</span>
            <div className="bubble-text">{streaming}</div>
          </div>
        )}
        {error && (
          <div className="bubble error">
            <span className="role">Note</span>
            <div className="bubble-text">{error}</div>
          </div>
        )}
      </div>
      <form
        className="assistant-compose"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <input
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder="Ask…"
          disabled={busy || !threadId}
          autoFocus
        />
        <button type="submit" disabled={busy || !draft.trim() || !threadId}>
          Send
        </button>
      </form>
    </div>
  );
}
