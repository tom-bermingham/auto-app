import { createRoot } from "react-dom/client";
import { useEffect, useState, lazy, Suspense } from "react";
import { PublicPage } from "./public_form/Submission";
import { api, useResource, warn } from "./hud/client";
import { X, ArrowRight } from "lucide-react";
import "./style.css";
import { Mobile } from "./Views";
import "./studio.css";
import "./craft.css";
import "./flow.css";
const Studio = lazy(() => import("./Studio"));
function Brand() {
  return (
    <strong className="brand">
      <svg width="23" height="20" viewBox="0 0 23 20" fill="currentColor">
        <path d="M0 19 10 1h4L4 19zm8 0 7.8-14L23 19h-4.7l-2.6-5.5-3 5.5Z" />
      </svg>
      AUTO
    </strong>
  );
}
function Toast() {
  const [note, set] = useState<any>(null);
  useEffect(() => {
    let timer = 0;
    function notice(e: Event) {
      const v = (e as CustomEvent).detail;
      set(typeof v === "string" ? { message: v } : v);
      clearTimeout(timer);
      timer = window.setTimeout(() => set(null), v?.act ? 9000 : 5000);
    }
    window.addEventListener("notice", notice);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("notice", notice);
    };
  }, []);
  return note ? (
    <div role="alert" className="toast">
      <span>{note.message}</span>
      {note.act && (
        <button
          className="toast-act"
          onClick={() => {
            set(null);
            note.act();
          }}
        >
          {note.label}
        </button>
      )}
      <button title="Dismiss" onClick={() => set(null)}>
        <X size={14} />
      </button>
    </div>
  ) : null;
}
function Login() {
  const status = useResource("auth/status");
  return (
    <main className="public">
      <form
        className="panel"
        onSubmit={(e) => {
          e.preventDefault();
          api(
            "auth/login",
            "POST",
            Object.fromEntries(new FormData(e.currentTarget)),
          )
            .then(() => location.reload())
            .catch(warn);
        }}
      >
        <Brand />
        <h1>Operator sign in</h1>
        {status?.setup_required ? (
          <p>
            Run <code>auto user add admin</code> in your terminal to create the
            first operator.
          </p>
        ) : (
          <>
            <label>
              Username
              <input
                name="username"
                autoComplete="username"
                autoFocus
                required
              />
            </label>
            <label>
              Password
              <input
                name="password"
                type="password"
                autoComplete="current-password"
                required
              />
            </label>
            <button className="primary">
              Sign in <ArrowRight size={16} />
            </button>
          </>
        )}
      </form>
    </main>
  );
}
function App() {
  const [session, set] = useState<any>();
  useEffect(() => {
    const token = new URLSearchParams(location.hash.slice(1)).get("bootstrap");
    if (token)
      history.replaceState(null, "", location.pathname + location.search);
    Promise.resolve(
      token ? api("v2/sessions", "POST", { bootstrap: token }) : null,
    )
      .then(() => api("auth/me"))
      .then(set)
      .catch(() => set(null));
  }, []);
  const [mobile, resize] = useState(matchMedia("(max-width: 680px)").matches);
  useEffect(() => {
    const media = matchMedia("(max-width: 680px)");
    const update = () => resize(media.matches);
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  return session === undefined ? null : session ? (
    mobile ? (
      <Mobile session={session} />
    ) : (
      <Suspense fallback={null}>
        <Studio session={session} />
      </Suspense>
    )
  ) : (
    <Login />
  );
}
const token = location.pathname.match(/^\/f\/([^/]+)$/)?.[1];
createRoot(document.getElementById("root")!).render(
  <>
    {token ? <PublicPage token={token} /> : <App />}
    <Toast />
  </>,
);
