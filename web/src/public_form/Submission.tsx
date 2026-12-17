import { useEffect, useState, type FormEvent } from "react";
import { ArrowRight, Check, Paperclip } from "lucide-react";

export function Submission({
  config,
  send,
  reject,
}: {
  config: any;
  send: (form: FormData) => Promise<void>;
  reject?: () => Promise<void>;
}) {
  const [pending, busy] = useState(false),
    [error, fail] = useState("");
  const fields: any[] = config.fields || [];
  async function decide(element?: HTMLFormElement) {
    if (pending) return;
    busy(true);
    fail("");
    try {
      if (!element) return await reject?.();
      const form = new FormData(element);
      for (const [key, value] of [...form])
        if (value instanceof File && !value.name) form.delete(key);
      const values: Record<string, unknown> = Object.create(null);
      for (const f of fields) {
        if (f.type === "file") {
          for (const file of form.getAll(f.name))
            if (
              file instanceof File &&
              f.max_bytes != null &&
              file.size > f.max_bytes
            )
              throw Error(
                `${f.label || f.name}: ${file.name} exceeds ${f.max_bytes} bytes`,
              );
          continue;
        }
        const v = form.get(f.name);
        values[f.name] =
          f.type === "multiselect"
            ? form.getAll(f.name)
            : f.type === "boolean"
              ? form.has(f.name)
              : f.type === "json" && v
                ? JSON.parse(String(v))
                : v;
        form.delete(f.name);
      }
      form.set("_fields_json", JSON.stringify(values));
      await send(form);
    } catch (err) {
      fail(String(err));
    } finally {
      busy(false);
    }
  }
  return (
    <form
      onSubmit={(e: FormEvent<HTMLFormElement>) => {
        e.preventDefault();
        void decide(e.currentTarget);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter" && (e.metaKey || e.ctrlKey))
          e.currentTarget.requestSubmit();
      }}
    >
      {config.description && <p>{config.description}</p>}
      {fields.map((f) => {
        const props = {
          name: f.name,
          required: f.required,
          placeholder: f.placeholder,
          defaultValue:
            typeof f.default === "object"
              ? JSON.stringify(f.default)
              : f.default,
        };
        return (
          <label key={f.name}>
            {f.label || f.name}
            {f.required ? " *" : ""}
            {f.type === "file" ? (
              <input
                type="file"
                name={f.name}
                multiple={f.multiple !== false}
                required={f.required}
                accept={
                  f.accept_mime?.join(",") ??
                  (Array.isArray(f.accept) ? f.accept.join(",") : f.accept)
                }
              />
            ) : f.type === "boolean" ? (
              <input
                type="checkbox"
                name={f.name}
                defaultChecked={f.default === true}
              />
            ) : f.type === "select" || f.type === "multiselect" ? (
              <select
                {...props}
                multiple={f.type === "multiselect"}
                defaultValue={
                  f.type === "multiselect" ? (f.default ?? []) : f.default
                }
              >
                {f.options?.map((o: any) => (
                  <option key={o.value ?? o} value={o.value ?? o}>
                    {o.label ?? o}
                  </option>
                ))}
              </select>
            ) : ["textarea", "json", "markdown"].includes(f.type) ? (
              <textarea rows={5} {...props} />
            ) : (
              <input {...props} type={f.type || "text"} step="any" />
            )}
          </label>
        );
      })}
      {config.allow_files !== false &&
        !fields.some((f) => f.type === "file") && (
          <label className="drop">
            <span>
              <Paperclip size={14} /> Attach files
            </span>
            <input type="file" name="file" multiple />
          </label>
        )}
      {error && <p role="alert">{error}</p>}
      <button className="primary" disabled={pending}>
        {pending ? "Submitting…" : config.submit_label || "Submit"}{" "}
        <ArrowRight size={15} />
      </button>
      {reject && (
        <button type="button" disabled={pending} onClick={() => void decide()}>
          Reject
        </button>
      )}
    </form>
  );
}

export function PublicPage({ token }: { token: string }) {
  const [schema, set] = useState<any>(),
    [error, fail] = useState(""),
    [done, finish] = useState("");
  const review = schema?.waiting_execution_id;
  const endpoint = `/f/${token}/submit${review ? `?execution_id=${encodeURIComponent(review)}` : ""}`;
  async function request(path: string, body?: FormData) {
    const res = await fetch(path, {
      credentials: "omit",
      body,
      method: body ? "POST" : "GET",
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw Error(data.message || "Link unavailable");
    return data;
  }
  useEffect(() => {
    request(`/api/public/forms/${token}`)
      .then(set)
      .catch((e) => fail(e.message));
  }, [token]);
  return (
    <main className="public">
      <article className="panel">
        {error ? (
          <p role="alert">{error}</p>
        ) : done ? (
          <>
            <Check />
            <h1>{done}</h1>
            <p>You can close this page.</p>
          </>
        ) : schema ? (
          <>
            <h1>{schema.config.title || schema.box_name}</h1>
            {schema.review_files?.map((f: any) => (
              <a href={f.url} key={f.url} target="_blank" rel="noreferrer">
                {f.display_name}
              </a>
            ))}
            {schema.requires_review && !schema.waiting_execution_id ? (
              <p>Nothing is waiting for review.</p>
            ) : (
              <Submission
                config={schema.config.review ? { ...schema.config, allow_files: false, submit_label: "Approve" } : schema.config}
                send={async (form) => {
                  await request(schema.config.review ? endpoint + "&approve=true" : endpoint, form);
                  finish(schema.config.review ? "Approved" : "Submission received");
                }}
                reject={
                  review
                    ? async () => {
                        await request(
                          `${endpoint}&reject=true`,
                          new FormData(),
                        );
                        finish("Submission rejected");
                      }
                    : undefined
                }
              />
            )}
          </>
        ) : (
          <p>Loading form…</p>
        )}
      </article>
    </main>
  );
}
