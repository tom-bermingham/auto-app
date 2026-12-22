import { Children, memo, type ReactNode } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ArrowUpRight, Check, Play, RotateCw, TriangleAlert } from "lucide-react";

export type Live = {
  message: string;
  steps: { label: string; box_id?: string }[];
  text: string;
  turn?: string;
  error?: string;
  permit?: any;
};

const plain = (n: ReactNode): string =>
  Children.toArray(n)
    .map((x) => (typeof x === "string" || typeof x === "number" ? x : ""))
    .join("");

/** Assistant text. A bold tool name becomes a way to get to that tool. */
export const Rich = memo(function Rich({
  text,
  boxes,
  jump,
}: {
  text: string;
  boxes: any[];
  jump: (id: string) => void;
}) {
  return (
    <div className="rich">
      <Markdown
        skipHtml
        disallowedElements={["img"]}
        remarkPlugins={[remarkGfm]}
        components={{
          strong({ children }) {
            const name = plain(children).trim().toLowerCase();
            const b = boxes.find((b) => b.name.toLowerCase() === name);
            return b ? (
              <button
                type="button"
                className="tool-link"
                onClick={() => jump(b.id)}
              >
                {children}
              </button>
            ) : (
              <strong>{children}</strong>
            );
          },
          a: ({ href, children }) => (
            <a href={href} target="_blank" rel="noreferrer">
              {children}
            </a>
          ),
          table: ({ children }) => (
            <div className="rich-table">
              <table>{children}</table>
            </div>
          ),
        }}
      >
        {text}
      </Markdown>
    </div>
  );
});

function Looked({ steps, jump }: { steps: any[]; jump: (id: string) => void }) {
  if (!steps?.length) return null;
  return (
    <details className="looked">
      <summary>
        Checked {steps.length} {steps.length === 1 ? "thing" : "things"}
      </summary>
      {steps.map((s, i) =>
        s.box_id ? (
          <button type="button" key={i} onClick={() => jump(s.box_id)}>
            {s.label}
            <ArrowUpRight size={12} />
          </button>
        ) : (
          <span key={i}>{s.label}</span>
        ),
      )}
    </details>
  );
}

function Problem({ text, retry }: { text: string; retry?: () => void }) {
  return (
    <div className="chat-error" role="alert">
      <TriangleAlert size={15} />
      <span>{text}</span>
      {retry && (
        <button type="button" onClick={retry}>
          <RotateCw size={13} />
          Try again
        </button>
      )}
    </div>
  );
}

function Permission({ permit }: { permit: any }) {
  const r = permit.route || {};
  return (
    <div className="permit" role="group" aria-label="Permission to use a model">
      <strong>
        Let {r.label || "this model"} answer questions about this project?
      </strong>
      <p>
        AUTO sends your question, how this project is set up and the brief to{" "}
        {r.location || "OpenRouter"}. To answer, it may also open files, recent
        runs and errors here. Passwords and keys are never sent.
      </p>
      <div className="chat-actions">
        <button
          type="button"
          className="primary"
          autoFocus
          onClick={() => permit.resolve("project")}
        >
          Allow for this project
        </button>
        <button type="button" onClick={() => permit.resolve("once")}>
          Just once
        </button>
        <button
          type="button"
          className="subtle"
          onClick={() => permit.resolve("cancel")}
        >
          Not now
        </button>
      </div>
      <details>
        <summary>See what is sent first</summary>
        <Context value={permit.scope} />
      </details>
    </div>
  );
}

/** The question being answered right now. */
export function LiveTurn({ live, boxes, jump, retry, stop }: any) {
  const now = live.steps.at(-1);
  return (
    <article className="turn">
      <p className="said">{live.message}</p>
      {live.permit ? (
        <Permission permit={live.permit} />
      ) : live.error ? (
        <Problem text={live.error} retry={retry} />
      ) : (
        <div className="reply">
          {live.text ? (
            <Rich text={live.text} boxes={boxes} jump={jump} />
          ) : (
            <p className="thinking" role="status">
              <span key={live.steps.length}>{now?.label || "Thinking"}</span>
            </p>
          )}
          <button type="button" className="stop" onClick={stop}>
            Stop
          </button>
        </div>
      )}
    </article>
  );
}

export function Turn({
  turn: t,
  mine,
  boxes,
  jump,
  ask,
  decide,
  busy,
  canEdit,
  stale,
  notice,
  run,
  last,
}: any) {
  const r = t.response || {},
    prop = r.proposal,
    seen = prop?.preview || {};
  // Older proposals repeat their preview in the text. Show it once.
  const text = String(r.text || "");
  const words =
    prop && seen.example && !seen.lines ? text.split("\n")[0] : text;
  const ready = prop && (!prop.status || prop.status === "ready");
  const old = prop && (stale || prop.status === "expired");
  return (
    <article className="turn">
      {!mine && <small className="who">{t.actor}</small>}
      <p className={"said" + (mine ? "" : " theirs")}>{t.message}</p>
      {t.status === "failed" ? (
        <Problem
          text={text || "That did not work."}
          retry={last ? () => ask(t.message) : undefined}
        />
      ) : t.status === "cancelled" || t.status === "interrupted" ? (
        <p className="quiet">Stopped</p>
      ) : t.model === "human" ? null : (
        <div className="reply">
          {words && <Rich text={words} boxes={boxes} jump={jump} />}
          {r.incomplete && (
            <p className="quiet">This answer was cut short.</p>
          )}
          {last && r.choices?.length > 0 && (
            <div className="chat-actions">
              {r.choices.map((c: string) => (
                <button type="button" key={c} onClick={() => ask(c)}>
                  {c}
                </button>
              ))}
            </div>
          )}
          {prop && (
            <section className={"change " + (prop.status || "ready")}>
              <h3>{prop.title || "Proposed change"}</h3>
              {seen.lines?.length > 1 && (
                <ul>
                  {seen.lines.map((l: string, i: number) => (
                    <li key={i}>{l}</li>
                  ))}
                </ul>
              )}
              {seen.example && <p className="proof">{seen.example}</p>}
              {seen.note && <p className="quiet">{seen.note}</p>}
              {seen.breaking_changes?.map((b: string, i: number) => (
                <p className="caution" key={i}>
                  {b}
                </p>
              ))}
              {ready && !old && canEdit && (
                <div className="chat-actions">
                  <button
                    type="button"
                    className="primary"
                    disabled={busy}
                    onClick={() => decide(prop, t.id, "apply")}
                  >
                    Apply changes
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => decide(prop, t.id, "dismiss")}
                  >
                    Discard
                  </button>
                  <button
                    type="button"
                    className="subtle"
                    disabled={busy}
                    onClick={() => decide(prop, t.id, "draft")}
                  >
                    Save as draft
                  </button>
                </div>
              )}
              {ready && !old && !canEdit && (
                <span className="quiet">
                  {decide
                    ? "Go back to now to apply this."
                    : "Open this project on a computer to apply it."}
                </span>
              )}
              {old && ready && (
                <div className="chat-actions">
                  <span className="quiet">
                    The project has changed since this was suggested.
                  </span>
                  <button type="button" onClick={() => ask(t.message)}>
                    <RotateCw size={13} />
                    Work it out again
                  </button>
                </div>
              )}
              {prop.status === "applied" && (
                <div className="chat-actions">
                  <span className="done">
                    <Check size={14} />
                    {notice?.notice || "Applied"}
                  </span>
                  {notice?.runBox && canEdit && (
                    <button
                      type="button"
                      className="primary"
                      onClick={() => run(notice.runBox.id)}
                    >
                      <Play size={12} />
                      Run {notice.runBox.name}
                    </button>
                  )}
                </div>
              )}
              {prop.status === "dismissed" && (
                <span className="quiet">Discarded</span>
              )}
              {ready && prop.patch && (
                <details>
                  <summary>Exact changes</summary>
                  <Context value={prop.patch} />
                </details>
              )}
            </section>
          )}
          <Looked steps={r.looked_at} jump={jump} />
        </div>
      )}
    </article>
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
