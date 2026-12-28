import { useEffect, useRef, useState } from "react";
import { api, postAssistantMessage } from "../api/client";
import type { ThreadMessage } from "../api/types";

export function Assistant({
  projectId,
  open,
  onClose,
}: {
  projectId: string;
  open: boolean;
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
    if (!open || !projectId) return;
    let cancelled = false;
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
  }, [open, projectId]);

  useEffect(() => {
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
  }, [messages, streaming]);

  if (!open) return null;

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
    <aside className="assistant" aria-label="Assistant">
      <div className="assistant-head">
        <h2>Assistant</h2>
        <button type="button" className="ghost-btn" onClick={onClose} style={{ boxShadow: "none", padding: "4px 8px" }}>
          Close
        </button>
      </div>
      <div className="assistant-thread" ref={scroller}>
        {!messages.length && !streaming && !error && (
          <div className="assistant-empty">Ask about this project’s instruments and publications.</div>
        )}
        {messages.map((m) => (
          <div key={m.id} className={`bubble ${m.role === "user" ? "user" : "assistant"}`}>
            <span className="role">{m.role}</span>
            {m.content}
          </div>
        ))}
        {streaming && (
          <div className="bubble assistant">
            <span className="role">assistant</span>
            {streaming}
          </div>
        )}
        {error && <div className="bubble assistant" style={{ color: "var(--fail)" }}>{error}</div>}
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
    </aside>
  );
}
