import { useEffect, useState } from "react";
import { Copy, Download, FileText, Trash2, UploadCloud } from "lucide-react";
import Markdown from "react-markdown";
import Papa from "papaparse";
import { api, size, warn } from "./client";

export function FileList({
  files,
  view,
}: {
  files: any[];
  view: (f: any) => void;
}) {
  const [scroll, set] = useState(0);
  const first = Math.max(0, Math.floor(scroll / 50) - 3);
  return !files.length ? (
    <p>No files in this generation.</p>
  ) : (
    <div
      style={{ maxHeight: 360, overflow: "auto" }}
      onScroll={(e) => set(e.currentTarget.scrollTop)}
    >
      <div style={{ height: files.length * 50, position: "relative" }}>
        {files.slice(first, first + 15).map((f, i) => (
          <button
            className="row"
            style={{ position: "absolute", top: (first + i) * 50, height: 49 }}
            key={f.id}
            onClick={() => view(f)}
          >
            <FileText size={16} />
            <span>{f.display_name}</span>
            <small>{size(f.byte_size)}</small>
          </button>
        ))}
      </div>
    </div>
  );
}

function Tree({
  value,
  name,
  depth = 0,
}: {
  value: any;
  name: string;
  depth?: number;
}) {
  if (!value || typeof value !== "object")
    return (
      <div>
        {name}: <code>{JSON.stringify(value)}</code>
      </div>
    );
  const keys = Object.keys(value);
  return (
    <details open={depth < 1}>
      <summary>
        {name} · {keys.length}
      </summary>
      {depth < 24 &&
        keys
          .slice(0, 200)
          .map((k) => (
            <Tree key={k} value={value[k]} name={k} depth={depth + 1} />
          ))}
      {keys.length > 200 && <small>First 200 entries</small>}
    </details>
  );
}

export function Viewer({ file: f }: { file: any }) {
  const url = `/api/files/${f.id}/content`;
  const [bytes, set] = useState<Uint8Array>(),
    [zoom, setZoom] = useState(1),
    [dim, dimensions] = useState("");
  const type = f.media_type.split(";")[0],
    ext = f.display_name.split(".").pop().toLowerCase();
  const media =
    (/^(audio|image|video)\//.test(type) && !type.includes("svg")) ||
    type === "application/pdf";
  useEffect(() => {
    if (media || !f.byte_size) return;
    const abort = new AbortController();
    fetch(url, { headers: { Range: "bytes=0-524287" }, signal: abort.signal })
      .then(async (r) => {
        if (!r.ok) throw Error(r.statusText);
        set(new Uint8Array(await r.arrayBuffer()));
      })
      .catch((e) => {
        if (!abort.signal.aborted) warn(e);
      });
    return () => abort.abort();
  }, [url]);
  function preview() {
    if (!f.byte_size) return <p>Empty file</p>;
    if (media) {
      if (type.startsWith("image"))
        return (
          <>
            <input
              aria-label="Zoom"
              type="range"
              min=".25"
              max="4"
              step=".25"
              value={zoom}
              onChange={(e) => setZoom(+e.target.value)}
            />
            <small>{dim}</small>
            <div className="scroll">
              <img
                src={url}
                style={{ width: `${100 * zoom}%` }}
                onLoad={(e) =>
                  dimensions(
                    `${e.currentTarget.naturalWidth} × ${e.currentTarget.naturalHeight}`,
                  )
                }
              />
            </div>
          </>
        );
      if (type.startsWith("audio")) return <audio controls src={url} />;
      if (type.startsWith("video")) return <video controls src={url} />;
      return <iframe title={f.display_name} src={url} />;
    }
    if (!bytes) return <p>Loading…</p>;
    const text = new TextDecoder().decode(bytes);
    if (ext === "md" || type === "text/markdown")
      return (
        <Markdown skipHtml disallowedElements={["img"]}>
          {text}
        </Markdown>
      );
    try {
      if (ext === "json" || type === "application/json")
        return <Tree name="root" value={JSON.parse(text)} />;
      if (ext === "csv" || ext === "jsonl") {
        const rows =
          ext === "csv"
            ? Papa.parse<string[]>(text, { preview: 200 }).data
            : text
                .trim()
                .split("\n")
                .slice(0, 200)
                .map((s) => Object.values(JSON.parse(s)).map(String));
        return (
          <table>
            <tbody>
              {rows.map((row, i) => (
                <tr key={i}>
                  {row.map((v: string, j: number) => (
                    <td key={j}>{v}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        );
      }
    } catch {
      return <pre>{text}</pre>;
    }
    if (type.startsWith("text/") || type.includes("xml"))
      return <pre>{text}</pre>;
    return (
      <pre>
        {Array.from(
          { length: Math.ceil(Math.min(bytes.length, 8192) / 16) },
          (_, i) =>
            `${(i * 16).toString(16).padStart(8, "0")}   ${[...bytes.slice(i * 16, i * 16 + 16)].map((b) => b.toString(16).padStart(2, "0")).join(" ")}`,
        ).join("\n")}
      </pre>
    );
  }
  return (
    <>
      <div className="line">
        <small>
          {f.media_type} · {size(f.byte_size)}
        </small>
        <button
          title="Copy SHA-256"
          onClick={() => navigator.clipboard.writeText(f.sha256).catch(warn)}
        >
          <Copy size={15} /> SHA
        </button>
        <a href={url} download={f.display_name}>
          <Download size={16} /> Download
        </a>
      </div>
      <div className="scroll preview">{preview()}</div>
      {bytes && bytes.length < f.byte_size && (
        <small>Partial preview. Download for full content.</small>
      )}
    </>
  );
}

export function Assets({ detail, config, update, reload }: any) {
  const [files, set] = useState<any[]>([]),
    [pending, busy] = useState(false);
  const path = `boxes/${detail.box.id}/assets`;
  const refresh = () =>
    api(path)
      .then((data) => set(data.committed_files))
      .catch(warn);
  useEffect(() => {
    refresh();
  }, [detail.box.current_generation_id]);
  const all = new Map<string, any>(
    files
      .filter((f) => f.display_name !== (config.table_filename || "table.json"))
      .map((f) => [f.display_name, f]),
  );
  for (const draft of detail.drafts)
    draft.op === "delete"
      ? all.delete(draft.display_name)
      : all.set(draft.display_name, draft);
  async function upload(list: FileList | null) {
    if (!list?.length) return;
    const form = new FormData();
    for (const file of list) form.append("file", file);
    busy(true);
    try {
      await api(path, "POST", form);
      reload();
    } catch (e) {
      warn(e);
    } finally {
      busy(false);
    }
  }
  const columns = config.columns || [],
    rows = config.rows || [];
  function change(i: number, k: string, value: unknown) {
    update({
      ...config,
      rows: rows.map((r: any, j: number) =>
        i === j ? { ...r, [k]: value } : r,
      ),
    });
  }
  return (
    <>
      <label
        className="drop"
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          upload(e.dataTransfer.files);
        }}
      >
        <UploadCloud />
        {pending ? "Uploading…" : "Drop files here, or browse"}
        <input
          type="file"
          multiple
          disabled={pending}
          onChange={(e) => {
            upload(e.target.files);
            e.target.value = "";
          }}
        />
      </label>
      {[...all.values()].map((f) => (
        <div className="line" key={f.display_name}>
          <span>{f.display_name}</span>
          <small>{size(f.byte_size)}</small>
          <button
            title="Stage removal"
            onClick={() =>
              api(`${path}/${encodeURIComponent(f.display_name)}`, "DELETE")
                .then(reload)
                .catch(warn)
            }
          >
            <Trash2 size={14} />
          </button>
        </div>
      ))}
      <small>Run sends these files to the next tool</small>
      <div className="scroll">
        <table>
          <thead>
            <tr>
              {columns.map((c: any) => (
                <th key={c.name}>{c.name}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((r: any, i: number) => (
              <tr key={i}>
                {columns.map((c: any) => (
                  <td key={c.name}>
                    {c.type === "file_ref" ? (
                      <select
                        value={r[c.name] || ""}
                        onChange={(e) => change(i, c.name, e.target.value)}
                      >
                        <option value="">None</option>
                        {[...all.keys()].map((n) => (
                          <option key={n}>{n}</option>
                        ))}
                      </select>
                    ) : c.type === "boolean" ? (
                      <input
                        type="checkbox"
                        checked={!!r[c.name]}
                        onChange={(e) => change(i, c.name, e.target.checked)}
                      />
                    ) : (
                      <input
                        type={c.type === "number" ? "number" : "text"}
                        value={r[c.name] ?? ""}
                        onChange={(e) =>
                          change(
                            i,
                            c.name,
                            c.type === "number"
                              ? +e.target.value
                              : e.target.value,
                          )
                        }
                      />
                    )}
                  </td>
                ))}
                <td>
                  <button
                    title="Remove row"
                    onClick={() =>
                      update({
                        ...config,
                        rows: rows.filter((_: any, j: number) => j !== i),
                      })
                    }
                  >
                    ×
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="line">
        <button onClick={() => update({ ...config, rows: [...rows, {}] })}>
          + Row
        </button>
        <input
          className="add-column"
          aria-label="New column"
          placeholder="+ Column"
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            const name = e.currentTarget.value.trim();
            e.currentTarget.value = "";
            if (name && !columns.some((c: any) => c.name === name))
              update({
                ...config,
                columns: [...columns, { name, type: "string" }],
              });
          }}
        />
      </div>
    </>
  );
}
