import { useEffect, useRef, useState } from "react";
import { api, postAssistantMessage } from "../api/client";
import type { ThreadMessage } from "../api/types";

export function Assistant({
  projectId,
  onClose,
}: {
  projectId: string;
  onClose: () => void;
}) {
  const [messages, setMessages] = useState<ThreadMessage[]>([]);
  const [threadId, setThreadId] = useState("");
  const [draft, setDraft] = useState("");
  const [streaming, setStreaming] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const abort = useRef<AbortController | null>(null);

  useEffect(() => {
    if (!projectId) return;
    let cancelled = false;
    setError("");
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
        if (!cancelled) setMessages(detail.messages);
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
  }, [messages, streaming, error]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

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
    setMessages((m) => [...m, userMsg]);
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
          } else if (frame.type === "done") {
            setStreaming("");
            setMessages((m) => [
              ...m,
              {
                id: frame.id,
                thread_id: threadId,
                role: "assistant",
                content: frame.content || acc,
                created_at_ms: Date.now(),
              },
            ]);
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
        {!messages.length && !streaming && !error && (
          <div className="assistant-empty">
            Ask about this project’s instruments and publications.
          </div>
        )}
        {messages.map((m) => (
          <div
            key={m.id}
            className={`bubble ${m.role === "user" ? "user" : "assistant"}`}
          >
            <span className="role">{m.role === "user" ? "You" : "AUTO"}</span>
            <div className="bubble-text">{m.content}</div>
          </div>
        ))}
        {streaming && (
          <div className="bubble assistant">
            <span className="role">AUTO</span>
            <div className="bubble-text">{streaming}</div>
          </div>
        )}
        {error && (
          <div className="bubble error">
            <span className="role">error</span>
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
