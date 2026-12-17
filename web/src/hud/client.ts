import { useEffect, useState } from "react";

let csrf = "";
export function warn(error: unknown) {
  window.dispatchEvent(
    new CustomEvent("notice", {
      detail: error instanceof Error ? error.message : String(error),
    }),
  );
}
export async function api(
  path: string,
  method = "GET",
  body?: unknown,
  signal?: AbortSignal,
) {
  const raw = body instanceof FormData || body instanceof File;
  const headers = new Headers();
  if (method !== "GET")
    headers.set(
      "Idempotency-Key",
      Array.from(crypto.getRandomValues(new Uint8Array(16)))
        .map((v) => v.toString(16).padStart(2, "0"))
        .join(""),
    );
  if (csrf) headers.set("X-CSRF-Token", csrf);
  if (body !== undefined && !raw)
    headers.set("Content-Type", "application/json");
  if (body instanceof File)
    headers.set(
      "Content-Type",
      body.name.endsWith(".zst") ? "application/zstd" : "application/toml",
    );
  const res = await fetch("/api/" + path, {
    method,
    headers,
    signal,
    body: raw ? body : JSON.stringify(body),
  });
  const text = await res.text();
  let data;
  try {
    data = JSON.parse(text);
  } catch {
    throw Error(text.slice(0, 200) || res.statusText);
  }
  if (!res.ok) throw Error(data.message || data.error || res.statusText);
  if (data.csrf_token) csrf = data.csrf_token;
  return data;
}
export function useResource(path: string, tick = 0, period = 0) {
  const [item, set] = useState<any>();
  useEffect(() => {
    if (!path) return;
    let active = true,
      timer = 0;
    const load = () =>
      api(path)
        .then((value) => {
          if (active) set({ path, value });
        })
        .catch((e) => {
          if (active) warn(e);
        })
        .finally(() => {
          if (active && period) timer = window.setTimeout(load, period);
        });
    load();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [path, tick, period]);
  return item?.path === path ? item?.value : null;
}
export const states = [
  "Idle",
  "Waiting for inputs",
  "Queued",
  "Waiting for review",
  "Running",
  "Succeeded",
  "Failed",
  "Cancelled",
];
export const size = (n: number) =>
  n < 1024
    ? `${n} B`
    : n < 1048576
      ? `${(n / 1024).toFixed(1)} KB`
      : `${(n / 1048576).toFixed(1)} MB`;
