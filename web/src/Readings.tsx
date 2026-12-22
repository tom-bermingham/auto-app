import { useEffect } from "react";
import { api } from "./hud/client";
import type { SpatialEngine } from "./engine";

// The same read-only projection used by lenses. Avoid eager projections on
// dense scenes and never request complete lists of generations.
export function Readings({
  graph,
  engine,
}: {
  graph: any;
  engine: SpatialEngine | null;
}) {
  if (!engine || graph.boxes.length > 8) return null;
  return (
    <>
      {graph.boxes.map((box: any) => {
        const state = graph.box_states?.[box.id];
        return state?.state === 5 &&
          ["fetch_data", "transform_data", "publish_files"].includes(
            box.app_id,
          ) ? (
          <Reading
            key={box.id}
            engine={engine}
            pid={graph.project.id}
            at={graph.cursor}
            box={box.id}
            gen={state.gen_seq}
            display={box.config.display}
            file={box.config.slots?.[0]?.source_filter}
          />
        ) : null;
      })}
    </>
  );
}
function Reading({ engine, pid, at, box, gen, file, display }: any) {
  useEffect(() => {
    let alive = true;
    const binding =
      display?.field && display?.row_key
        ? { row_key: display.row_key, row_id: String(display.row_id) }
        : {};
    const abort = new AbortController();
    const timer = window.setTimeout(
      () => {
        api(
          "v2/projects/" + pid + "/inspect",
          "POST",
          {
            at,
            definition: { box, ...binding, file, items: [{ kind: "table" }] },
            limit: 2,
          },
          abort.signal,
        )
          .then((data) => {
            if (
              !alive ||
              data.unavailable ||
              data.box !== box ||
              !data.rows?.length
            )
              return;
            const rows = data.rows;
            let text =
              data.total +
              " " +
              (data.total === 1 ? "row" : "rows") +
              " · " +
              data.file;
            if (display?.field) {
              let value = rows[0]?.[display.field];
              let unit = display.unit ?? display.field;
              if (value === undefined && rows[0] && typeof rows[0] === "object") {
                const numericFields = Object.keys(rows[0]).filter(
                  (k) => typeof rows[0][k] === "number",
                );
                if (numericFields.length === 1) {
                  value = rows[0][numericFields[0]];
                  unit = numericFields[0];
                }
              }
              if (typeof value === "number") {
                const formatted = Number.isInteger(value)
                  ? String(value)
                  : value.toFixed(2);
                text = formatted + " " + unit;
              } else if (typeof value === "string")
                text = "“" + value.slice(0, 64) + "”";
              else return;
            } else if (data.total === rows.length) {
              const numbers = data.fields.filter((k: string) =>
                rows.some((row: any) => typeof row[k] === "number"),
              );
              if (numbers.length === 1) {
                const field = numbers[0];
                const values = rows.map((r: any) =>
                  typeof r[field] === "object" ? "—" : String(r[field] ?? "—"),
                );
                text = values
                  .map((v: any, i: number) =>
                    typeof rows[i][field] === "number"
                      ? v + " " + field
                      : "“" + v + "”",
                  )
                  .join("  ·  ");
              }
            }
            engine.readings.set(box, text);
            engine.dirty();
          })
          .catch(() => {
            /* Keep the recorded generation label when no preview is available. */
          });
      },
      at ? 70 : 0,
    );
    return () => {
      alive = false;
      abort.abort();
      window.clearTimeout(timer);
      engine.readings.delete(box);
    };
  }, [pid, box, engine, gen, at, file, JSON.stringify(display)]);
  return null;
}
