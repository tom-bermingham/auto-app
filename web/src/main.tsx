import { createRoot } from "react-dom/client";
import { useEffect, useState } from "react";
import Studio from "./studio/Studio";
import "./style.css";

function Toast() {
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    let timer = 0;
    const onNotice = (e: Event) => {
      const detail = (e as CustomEvent).detail;
      setNote(typeof detail === "string" ? detail : String(detail?.message ?? detail));
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setNote(null), 4200);
    };
    window.addEventListener("notice", onNotice);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("notice", onNotice);
    };
  }, []);
  if (!note) return null;
  return (
    <div className="toast" role="status">
      {note}
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <>
    <Studio />
    <Toast />
  </>,
);
