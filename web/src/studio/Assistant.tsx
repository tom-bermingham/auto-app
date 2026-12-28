import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, api, postAssistantMessage } from "../api/client";
import type { Proposal, ThreadMessage } from "../api/types";
import { proposalPlainLanguage } from "./display";

type ChatItem =
  | { kind: "message"; message: ThreadMessage }
  | { kind: "proposal"; proposal: Proposal; applied?: boolean; stale?: boolean; error?: string };

const AI_SETUP_HINT =
  "Add your OpenRouter key (OPENROUTER_API_KEY) to the .env file in your AUTO folder, then restart AUTO.";

function humanAskError(err: unknown): string {
  if (err instanceof ApiError) {
    const base = err.message?.trim() || `Request failed (${err.status})`;
    if (err.status === 503 || err.status === 500 || err.status === 401) {
      if (/openrouter|api.?key|not configured|unauthorized/i.test(base)) return base;
      return `${base} — ${AI_SETUP_HINT}`;
    }
    return base;
  }
  if (err instanceof Error) {
    if (/failed to fetch|networkerror|load failed/i.test(err.message)) {
      return "Couldn’t reach AUTO. Check that the server is running, then try again.";
    }
    return err.message || "Ask failed";
  }
  return String(err);
}

function withKeyHint(message: string): string {
  const msg = message.trim() || "Ask failed";
  if (/openrouter|api.?key|not configured|unauthorized|401|503|500/i.test(msg)) {
    return /OPENROUTER_API_KEY/.test(msg) ? msg : `${msg} — ${AI_SETUP_HINT}`;
  }
  return msg;
}

export function Assistant({
  projectId,
  onClose,
  onApplied,
  aiConfigured,
  onRecheckAi,
}: {
  projectId: string;
  onClose: () => void;
  onApplied?: () => void | Promise<void>;
  /** false = show setup notice; true = ready; null = unknown */
  aiConfigured: boolean | null;
  onRecheckAi?: () => void | Promise<void>;
}) {
  const [items, setItems] = useState<ChatItem[]>([]);
  const [threadId, setThreadId] = useState("");
  const [draft, setDraft] = useState("");
  const [streaming, setStreaming] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [retryText, setRetryText] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [applyingId, setApplyingId] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const abort = useRef<AbortController | null>(null);
  const seenProposals = useRef<Set<string>>(new Set());

  const showAiNotice = aiConfigured === false;

  useEffect(() => {
    if (!projectId) return;
    let cancelled = false;
    setError("");
    setRetryText(null);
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
        if (!cancelled) setError(humanAskError(e));
      }
    })();
    return () => {
      cancelled = true;
      abort.current?.abort();
    };
  }, [projectId]);

  useEffect(() => {
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
  }, [items, streaming, error, showAiNotice]);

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

  const sendText = useCallback(
    async (text: string) => {
      const trimmed = text.trim();
      if (!trimmed || !threadId || busy) return;

      setDraft(trimmed);
      setError("");
      setRetryText(null);
      setBusy(true);
      setStreaming("");

      const userMsg: ThreadMessage = {
        id: `local-${Date.now()}`,
        thread_id: threadId,
        role: "user",
        content: trimmed,
        created_at_ms: Date.now(),
      };
      setItems((m) => [...m, { kind: "message", message: userMsg }]);

      abort.current?.abort();
      abort.current = new AbortController();
      let acc = "";
      let terminal: "done" | "error" | null = null;

      const fail = (message: string) => {
        terminal = "error";
        setStreaming("");
        setError(withKeyHint(message));
        setRetryText(trimmed);
        // Keep the draft so the user can edit or retry
        setDraft(trimmed);
      };

      try {
        await postAssistantMessage(
          projectId,
          threadId,
          trimmed,
          (frame) => {
            if (frame.type === "delta") {
              acc += frame.text;
              setStreaming(acc);
            } else if (frame.type === "proposal") {
              pushProposal(frame.proposal);
            } else if (frame.type === "done") {
              terminal = "done";
              setStreaming("");
              setDraft("");
              setRetryText(null);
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
              fail(frame.message || "Ask failed");
            }
          },
          "openrouter/auto",
          abort.current.signal,
        );
        if (terminal === null && !abort.current.signal.aborted) {
          fail(
            acc
              ? "The reply ended before it finished. Try again."
              : "No reply came back. Check your connection and try again.",
          );
        }
      } catch (e) {
        if ((e as Error).name !== "AbortError") {
          fail(humanAskError(e));
        }
      } finally {
        setBusy(false);
      }
    },
    [busy, projectId, threadId],
  );

  const send = async () => {
    const text = draft.trim();
    if (!text) return;
    await sendText(text);
  };

  const retry = async () => {
    const text = (retryText ?? draft).trim();
    if (!text) return;
    setItems((prev) => {
      const last = prev[prev.length - 1];
      if (
        last?.kind === "message" &&
        last.message.role === "user" &&
        last.message.content === text &&
        String(last.message.id).startsWith("local-")
      ) {
        return prev.slice(0, -1);
      }
      return prev;
    });
    setDraft(text);
    await sendText(text);
  };

  const recheck = async () => {
    setChecking(true);
    try {
      await onRecheckAi?.();
    } catch (e) {
      setError(humanAskError(e));
    } finally {
      setChecking(false);
    }
  };

  return (
    <div className="side-sheet-body" aria-label="Assistant">
      <div className="side-sheet-head">
        <div>
          <h2>Ask</h2>
        </div>
        <button type="button" className="sheet-close" onClick={onClose}>
          Close
        </button>
      </div>

      {showAiNotice && (
        <div className="assistant-ai-notice" role="status">
          <p className="assistant-ai-notice-title">AI isn’t connected yet</p>
          <p className="assistant-ai-notice-body">{AI_SETUP_HINT}</p>
          <button
            type="button"
            className="assistant-ai-check"
            disabled={checking}
            onClick={() => void recheck()}
          >
            {checking ? "Checking…" : "Check again"}
          </button>
        </div>
      )}

      <div className="assistant-thread" ref={scroller}>
        {!items.length && !streaming && !error && !showAiNotice && (
          <div className="assistant-empty">
            Ask about the boxes on this canvas.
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
          <div className="bubble error" role="alert">
            <span className="role">Couldn’t finish</span>
            <div className="bubble-text">{error}</div>
            {retryText && (
              <button
                type="button"
                className="assistant-retry"
                disabled={busy}
                onClick={() => void retry()}
              >
                Retry
              </button>
            )}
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
