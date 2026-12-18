import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, errorMessage, Overview, Session, TransferMode, WorkspaceListing } from "./api";
import "./App.css";

const wsKey = (w: { accountId: string; orgId: string }) => `${w.accountId}/${w.orgId}`;
const shortId = (id: string) => id.slice(0, 8);

function timeAgo(ms: number): string {
  if (!ms) return "never";
  const minutes = Math.round((Date.now() - ms) / 60000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `${hours}h ago`;
  return `${Math.round(hours / 24)}d ago`;
}

type Toast = { text: string; error: boolean; id: number };

/** An action that quits Claude, waiting for the user to confirm. */
type Pending = {
  title: string;
  body: string;
  confirmLabel: string;
  run: () => Promise<string>;
};

export default function App() {
  const [data, setData] = useState<Overview | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [pending, setPending] = useState<Pending | null>(null);
  const [working, setWorking] = useState(false);
  const [toast, setToast] = useState<Toast | null>(null);

  const refresh = useCallback(async () => {
    try {
      setData(await api.overview());
      setLoadError(null);
    } catch (e) {
      setLoadError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    // Claude can be opened / closed or switch accounts outside this app.
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  const name = useCallback(
    (accountId: string) => data?.nicknames[accountId] || `Account ${shortId(accountId)}`,
    [data],
  );

  // Hide empty org folders; Claude creates one per org for every account it has seen.
  const workspaces = useMemo(
    () => (data?.workspaces ?? []).filter((w) => w.sessions.length > 0 || w.unreadable.length > 0),
    [data],
  );
  const accounts = useMemo(() => {
    const ids = new Set((data?.workspaces ?? []).map((w) => w.accountId));
    data?.snapshots.forEach((s) => ids.add(s.accountId));
    if (data?.activeAccount) ids.add(data.activeAccount);
    return [...ids].sort();
  }, [data]);

  const label = (w: WorkspaceListing) => {
    const sameAccount = workspaces.filter((x) => x.accountId === w.accountId).length > 1;
    return sameAccount ? `${name(w.accountId)} · org ${shortId(w.orgId)}` : name(w.accountId);
  };

  const current = workspaces.find((w) => wsKey(w) === selected) ?? workspaces[0];
  const targets = workspaces.filter((w) => current && wsKey(w) !== wsKey(current));
  const sessions = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = current?.sessions ?? [];
    return q ? list.filter((s) => `${s.title} ${s.cwd}`.toLowerCase().includes(q)) : list;
  }, [current, query]);

  const showToast = (text: string, error = false) => setToast({ text, error, id: Date.now() });
  const clearToast = useCallback(() => setToast(null), []);

  const confirmAndRun = async () => {
    if (!pending || working) return;
    setWorking(true);
    try {
      showToast(await pending.run());
    } catch (e) {
      showToast(errorMessage(e), true);
    } finally {
      setWorking(false);
      setPending(null);
      refresh();
    }
  };

  const restartNote = data?.claudeRunning ? " Claude will quit and reopen." : "";

  const askTransfer = (session: Session, target: WorkspaceListing, mode: TransferMode) =>
    current &&
    setPending({
      title: `${mode === "copy" ? "Copy" : "Move"} conversation`,
      body:
        `"${session.title}" → ${label(target)}.` +
        (mode === "copy"
          ? " A separate copy is created; the original stays in this account."
          : " It will be removed from this account's list.") +
        restartNote,
      confirmLabel: mode === "copy" ? "Copy" : "Move",
      run: async () => {
        await api.transfer(current, session.id, target, mode);
        return `${mode === "copy" ? "Copied" : "Moved"} to ${label(target)}`;
      },
    });

  const askSaveLogin = () =>
    data?.activeAccount &&
    setPending({
      title: "Save login",
      body: `Save the current sign-in of ${name(data.activeAccount)} so you can switch back to it later.${restartNote}`,
      confirmLabel: "Save login",
      run: async () => {
        await api.saveLogin();
        return `Login saved for ${name(data.activeAccount!)}`;
      },
    });

  const askSwitch = (accountId: string) =>
    setPending({
      title: "Switch account",
      body: `Sign Claude in as ${name(accountId)}. The current account's login is saved first.${restartNote}`,
      confirmLabel: "Switch",
      run: async () => {
        await api.switchAccount(accountId);
        return `Switched to ${name(accountId)}`;
      },
    });

  const rename = async (accountId: string) => {
    const next = window.prompt("Nickname for this account (e.g. work@gmail.com)", data?.nicknames[accountId] ?? "");
    if (next === null) return;
    try {
      await api.setNickname(accountId, next);
      refresh();
    } catch (e) {
      showToast(errorMessage(e), true);
    }
  };

  if (loadError) {
    return (
      <main className="center">
        <p className="error-text">Could not read Claude's data: {loadError}</p>
        <button onClick={refresh}>Try again</button>
      </main>
    );
  }
  if (!data) return <main className="center muted">Loading…</main>;

  return (
    <main>
      <header className="topbar">
        <h1>Claude Conversation Manager</h1>
        <span className={`status ${data.claudeRunning ? "on" : ""}`}>
          Claude {data.claudeRunning ? "running" : "closed"}
        </span>
        <button className="ghost" onClick={refresh}>Refresh</button>
      </header>

      <section className="accounts">
        {accounts.map((id) => {
          const active = id === data.activeAccount;
          const snap = data.snapshots.find((s) => s.accountId === id);
          return (
            <div key={id} className={`account ${active ? "active" : ""}`}>
              <div className="account-head">
                <button className="link" title="Rename" onClick={() => rename(id)}>{name(id)}</button>
                {active && <span className="badge">Signed in</span>}
              </div>
              <div className="muted small">
                {shortId(id)} · login {snap ? `saved ${timeAgo(snap.savedAt)}` : "not saved"}
              </div>
              <div className="account-actions">
                {active ? (
                  <button onClick={askSaveLogin}>Save login</button>
                ) : (
                  <button disabled={!snap} title={snap ? "" : "Sign in to this account once and click Save login"} onClick={() => askSwitch(id)}>
                    Switch to this
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </section>

      {workspaces.length === 0 ? (
        <p className="center muted">No Claude Code desktop sessions found.</p>
      ) : (
        <>
          <div className="toolbar">
            <Tabs
              items={workspaces.map((w) => ({ key: wsKey(w), label: `${label(w)} (${w.sessions.length})` }))}
              active={current ? wsKey(current) : ""}
              onSelect={setSelected}
            />
            <input className="search" placeholder="Search title or folder" value={query} onChange={(e) => setQuery(e.target.value)} />
          </div>

          {current && current.unreadable.length > 0 && (
            <p className="warning small">{current.unreadable.length} session file(s) could not be read: {current.unreadable.join("; ")}</p>
          )}

          <ul className="sessions">
            {sessions.map((s) => (
              <li key={s.id} className="session">
                <div className="session-main">
                  <div className="session-title">
                    {s.title}
                    {s.archived && <span className="badge muted-badge">Archived</span>}
                    {!s.hasTranscript && <span className="badge warn-badge" title="Copy needs the transcript in ~/.claude/projects">No transcript</span>}
                  </div>
                  <div className="muted small">{s.cwd} · {timeAgo(s.lastActivityAt)}</div>
                </div>
                <div className="session-actions">
                  {targets.map((t) => (
                    <span key={wsKey(t)} className="target">
                      {targets.length > 1 && <span className="muted small">{label(t)}</span>}
                      <button onClick={() => askTransfer(s, t, "copy")} title={`Copy to ${label(t)}`}>Copy</button>
                      <button onClick={() => askTransfer(s, t, "move")} title={`Move to ${label(t)}`}>Move</button>
                    </span>
                  ))}
                </div>
              </li>
            ))}
            {sessions.length === 0 && <li className="muted center">No sessions match.</li>}
          </ul>
        </>
      )}

      <Modal pending={pending} working={working} onCancel={() => !working && setPending(null)} onConfirm={confirmAndRun} />
      <ToastView toast={toast} onDone={clearToast} />
    </main>
  );
}

/** Segmented control with a sliding pill (transitions.dev "tabs sliding"). */
function Tabs({ items, active, onSelect }: { items: { key: string; label: string }[]; active: string; onSelect: (k: string) => void }) {
  const barRef = useRef<HTMLDivElement>(null);
  const pillRef = useRef<HTMLSpanElement>(null);
  const firstPaint = useRef(true);

  useLayoutEffect(() => {
    const move = (animate: boolean) => {
      const pill = pillRef.current;
      const tab = barRef.current?.querySelector<HTMLElement>('[aria-selected="true"]');
      if (!pill || !tab) return;
      const prev = pill.style.transition;
      if (!animate) pill.style.transition = "none";
      pill.style.transform = `translateX(${tab.offsetLeft}px)`;
      pill.style.width = `${tab.offsetWidth}px`;
      if (!animate) {
        void pill.offsetWidth;
        pill.style.transition = prev;
      }
    };
    move(!firstPaint.current);
    firstPaint.current = false;
    const onResize = () => move(false);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [active, items]);

  return (
    <div className="t-tabs" role="tablist" ref={barRef}>
      <span className="t-tabs-pill" aria-hidden="true" ref={pillRef} />
      {items.map((it) => (
        <button key={it.key} className="t-tab" role="tab" aria-selected={it.key === active} onClick={() => onSelect(it.key)}>
          {it.label}
        </button>
      ))}
    </div>
  );
}

const MODAL_CLOSE_MS = 150;

/** Confirm dialog (transitions.dev "modal open / close"). Keeps the last content while it animates out. */
function Modal({ pending, working, onCancel, onConfirm }: { pending: Pending | null; working: boolean; onCancel: () => void; onConfirm: () => void }) {
  const [shown, setShown] = useState<Pending | null>(null);
  const [phase, setPhase] = useState<"open" | "closing" | "closed">("closed");

  useEffect(() => {
    if (pending) {
      setShown(pending);
      // Next frame, so the element is painted at its pre-open scale before the class flips.
      const raf = requestAnimationFrame(() => setPhase("open"));
      return () => cancelAnimationFrame(raf);
    }
    setPhase((p) => (p === "closed" ? p : "closing"));
    const t = setTimeout(() => setPhase("closed"), MODAL_CLOSE_MS);
    return () => clearTimeout(t);
  }, [pending]);

  if (phase === "closed" && !pending) return null;
  return (
    <div className={`backdrop ${phase === "open" ? "is-open" : ""}`} onClick={onCancel}>
      <div className={`t-modal dialog ${phase === "open" ? "is-open" : phase === "closing" ? "is-closing" : ""}`} role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{shown?.title}</h2>
        <p>{shown?.body}</p>
        <div className="dialog-actions">
          <button className="ghost" onClick={onCancel} disabled={working}>Cancel</button>
          <button className="primary" onClick={onConfirm} disabled={working}>
            {working ? <span className="t-shimmer" data-text="Working…">Working…</span> : shown?.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

const TOAST_VISIBLE_MS = 3500;
const TOAST_CLOSE_MS = 250;

/** Bottom toast (transitions.dev "toast open / close"). */
function ToastView({ toast, onDone }: { toast: Toast | null; onDone: () => void }) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!toast) return;
    const raf = requestAnimationFrame(() => setOpen(true));
    const hide = setTimeout(() => setOpen(false), toast.error ? TOAST_VISIBLE_MS * 2 : TOAST_VISIBLE_MS);
    const done = setTimeout(onDone, (toast.error ? TOAST_VISIBLE_MS * 2 : TOAST_VISIBLE_MS) + TOAST_CLOSE_MS);
    return () => {
      cancelAnimationFrame(raf);
      clearTimeout(hide);
      clearTimeout(done);
      setOpen(false);
    };
  }, [toast, onDone]);
  if (!toast) return null;
  return (
    <div className={`t-toast toast ${toast.error ? "toast-error" : ""} ${open ? "is-open" : ""}`} role="status">
      {toast.text}
    </div>
  );
}
