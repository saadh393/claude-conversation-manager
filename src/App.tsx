import { CSSProperties, DragEvent, MouseEvent, ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errorMessage, Overview, Session, Snapshot, TransferMode, WorkspaceListing } from "./api";
import "./App.css";

const wsKey = (w: { accountId: string; orgId: string }) => `${w.accountId}/${w.orgId}`;
const shortId = (id: string) => id.slice(0, 8);
const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
const conversations = (n: number) => `${n} conversation${n === 1 ? "" : "s"}`;

function timeAgo(ms: number): string {
  if (!ms) return "never";
  const minutes = Math.round((Date.now() - ms) / 60000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `${hours}h ago`;
  return `${Math.round(hours / 24)}d ago`;
}

interface Account {
  id: string;
  name: string;
  /** Signed in to the main Claude window. */
  active: boolean;
  /** Open in a Claude window of its own. */
  windowed: boolean;
  snapshot?: Snapshot;
  /** Workspaces (one per organization) worth showing; the one the account uses comes first. */
  places: WorkspaceListing[];
}

function toAccounts(data: Overview): Account[] {
  const ids = new Set([...data.workspaces, ...data.snapshots, ...(data.active ? [data.active] : [])].map((x) => x.accountId));
  return [...ids]
    .map((id) => {
      const active = data.active?.accountId === id;
      const snapshot = data.snapshots.find((s) => s.accountId === id);
      const homeOrg = (active && data.active?.orgId) || snapshot?.orgId;
      const own = data.workspaces.filter((w) => w.accountId === id);
      // Claude creates an empty folder per organization for every account it has seen, so hide
      // those, but keep the account's own organization: a new account must be able to receive.
      let places = own.filter((w) => w.orgId !== homeOrg && w.sessions.length + w.unreadable.length > 0);
      if (homeOrg) {
        const home = own.find((w) => w.orgId === homeOrg);
        places.unshift(home ?? { accountId: id, orgId: homeOrg, sessions: [], unreadable: [] });
      }
      if (places.length === 0) places = own;
      return { id, name: data.nicknames[id] || `Account ${shortId(id)}`, active, windowed: data.openWindows.includes(id), snapshot, places };
    })
    .sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
}

function statusOf(account: Account): string {
  if (account.active) return "In the main window";
  if (account.windowed) return "In its own window";
  return account.snapshot ? `Login saved ${timeAgo(account.snapshot.savedAt)}` : "Login not saved";
}

type Toast = { text: string; error: boolean };

/** What an action leaves on screen: a short toast, or a dialog when there is more to read. */
type Outcome = { toast: string } | { dialog: Dialog };

type Dialog = {
  title: string;
  body: string;
  items?: { text: string; note?: string }[];
  /** The last action is the primary one. Without actions the dialog only informs. */
  actions: { label: string; run: () => Promise<Outcome> }[];
};

const LISTED_ITEMS = 5;

export default function App() {
  const [data, setData] = useState<Overview | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [viewKey, setViewKey] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [targetKey, setTargetKey] = useState<string | null>(null);
  const [dragged, setDragged] = useState<Session[]>([]);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [working, setWorking] = useState<string | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const rangeStart = useRef<string | null>(null);
  const dragLabel = useRef<HTMLDivElement>(null);
  const lastRefresh = useRef(0);

  const refresh = useCallback(async () => {
    const id = ++lastRefresh.current;
    try {
      const next = await api.overview();
      if (id !== lastRefresh.current) return; // a newer refresh already answered
      setData(next);
      setLoadError(null);
    } catch (e) {
      if (id === lastRefresh.current) setLoadError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    // Claude can be opened / closed or switch accounts outside this app.
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  const accounts = useMemo(() => (data ? toAccounts(data) : []), [data]);
  const places = useMemo(
    () =>
      accounts.flatMap((account) =>
        account.places.map((ws) => ({
          key: wsKey(ws),
          ws,
          account,
          label: account.places.length > 1 ? `${account.name}, org ${shortId(ws.orgId)}` : account.name,
        })),
      ),
    [accounts],
  );
  type Place = (typeof places)[number];

  const current =
    places.find((p) => p.key === viewKey) ??
    places.find((p) => p.account.active) ??
    places.find((p) => p.ws.sessions.length > 0) ??
    places[0];
  const currentKey = current?.key;
  // Stay on the account being viewed when a switch changes which one is signed in.
  useEffect(() => {
    if (currentKey) setViewKey(currentKey);
  }, [currentKey]);
  const targets = places.filter((p) => p !== current);
  const target = targets.find((p) => p.key === targetKey) ?? targets.find((p) => p.account.active) ?? targets[0];

  const all = current?.ws.sessions ?? [];
  const q = query.trim().toLowerCase();
  const visible = q ? all.filter((s) => `${s.title} ${s.cwd}`.toLowerCase().includes(q)) : all;
  const picked = all.filter((s) => selected.has(s.id));
  const pickedVisible = visible.filter((s) => selected.has(s.id)).length;
  const hidden = picked.length - pickedVisible;

  const clearSelection = useCallback(() => {
    setSelected(new Set());
    rangeStart.current = null;
  }, []);

  useEffect(() => {
    if (dialog) return; // Escape belongs to the dialog
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && clearSelection();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dialog, clearSelection]);

  const view = (key: string) => {
    if (key === current?.key) return;
    setViewKey(key);
    setQuery("");
    clearSelection();
  };

  /** Click toggles one row; Shift-click gives every row since the last click the same state. */
  const toggle = (session: Session, e: MouseEvent) => {
    const on = !selected.has(session.id);
    const from = e.shiftKey ? visible.findIndex((s) => s.id === rangeStart.current) : -1;
    const to = visible.indexOf(session);
    const rows = from < 0 ? [session] : visible.slice(Math.min(from, to), Math.max(from, to) + 1);
    const next = new Set(selected);
    rows.forEach((s) => (on ? next.add(s.id) : next.delete(s.id)));
    setSelected(next);
    rangeStart.current = session.id;
  };

  const toggleAll = () => {
    const next = new Set(selected);
    const on = pickedVisible < visible.length;
    visible.forEach((s) => (on ? next.add(s.id) : next.delete(s.id)));
    setSelected(next);
  };

  const run = async (action: Dialog["actions"][number]) => {
    if (working) return;
    setWorking(action.label);
    setToast(null);
    try {
      const outcome = await action.run();
      if ("toast" in outcome) setToast({ text: outcome.toast, error: false });
      setDialog("dialog" in outcome ? outcome.dialog : null);
    } catch (e) {
      setToast({ text: errorMessage(e), error: true });
      setDialog(null);
    } finally {
      setWorking(null);
      refresh();
    }
  };

  /** Says which Claude windows an action restarts: the main one, and the own windows of these accounts. */
  const restartNote = (windows: Account[] = []) => {
    const names = [...(data?.claudeRunning ? ["main window"] : []), ...windows.filter((a) => a.windowed).map((a) => `${a.name} window`)];
    return names.length > 0 ? ` The ${names.join(" and the ")} will quit and reopen, which stops any session still running there.` : "";
  };

  const askTransfer = (sessions: Session[], to: Place, modes: TransferMode[]) => {
    if (!current || sessions.length === 0) return;
    const from = current.ws;
    const what = sessions.length === 1 ? "conversation" : conversations(sessions.length);
    const noTranscript = sessions.filter((s) => !s.hasTranscript).length;
    const notes = {
      copy: "The other account gets its own separate version, and nothing here changes.",
      move: "Moved conversations leave this account's list. A backup is kept.",
    };
    const transfer = async (mode: TransferMode): Promise<Outcome> => {
      const { done, failed } = await api.transfer(from, sessions.map((s) => s.id), to.ws, mode);
      const verb = mode === "copy" ? "copied" : "moved";
      // Whatever failed stays selected, ready for another try.
      setSelected(new Set(failed.map((f) => f.sessionId)));
      if (failed.length === 0) return { toast: `${conversations(done.length)} ${verb} to ${to.label}` };
      return {
        dialog: {
          title: `${failed.length} of ${sessions.length} not ${verb}`,
          body: done.length > 0 ? `The other ${done.length} went to ${to.label}.` : "Nothing was changed.",
          items: failed.map((f) => ({
            text: sessions.find((s) => s.id === f.sessionId)?.title ?? f.sessionId,
            note: f.error.message,
          })),
          actions: [],
        },
      };
    };
    const verb = modes.length > 1 ? "Copy or move" : modes[0] === "copy" ? "Copy" : "Move";
    const items = sessions.slice(0, LISTED_ITEMS).map((s) => ({ text: s.title }));
    if (sessions.length > LISTED_ITEMS) items.push({ text: `and ${sessions.length - LISTED_ITEMS} more` });
    setDialog({
      title: `${verb} ${what} to ${to.label}`,
      body:
        modes.map((m) => notes[m]).join(" ") +
        (modes.includes("copy") && noTranscript > 0 ? ` ${noTranscript} without a transcript may not copy.` : "") +
        restartNote([current.account, to.account]),
      items,
      actions: modes.map((mode) => ({ label: mode === "copy" ? "Copy" : "Move", run: () => transfer(mode) })),
    });
  };

  const askSaveLogin = (account: Account) =>
    setDialog({
      title: `Save the login for ${account.name}`,
      body: `You can then switch back to it without signing in. Switching away also saves it for you.${restartNote()}`,
      actions: [
        {
          label: "Save login",
          run: async () => {
            await api.saveLogin();
            return { toast: `Login saved for ${account.name}` };
          },
        },
      ],
    });

  const signedIn = accounts.find((a) => a.active);
  const saveFirst = signedIn ? `The login for ${signedIn.name} is saved first, so you can switch back.` : "";

  const askSwitch = (account: Account) =>
    setDialog({
      title: `Switch to ${account.name}`,
      body: `${saveFirst || "Claude is signed out, so there is no current login to save."}${restartNote()}`,
      actions: [
        {
          label: signedIn ? "Save and switch" : "Switch",
          run: async () => {
            await api.switchAccount(account.id);
            return { toast: signedIn ? `${signedIn.name} saved, now using ${account.name}` : `Now using ${account.name}` };
          },
        },
      ],
    });

  const askAddAccount = () =>
    setDialog({
      title: "Add an account",
      body: `Claude opens on its sign-in screen. Sign in with the new account there and it shows up in this list. ${saveFirst} Do not use Sign out in Claude, since that can cancel a saved login.${restartNote()}`,
      actions: [
        {
          label: "Open sign-in",
          run: async () => {
            await api.addAccount();
            return { toast: "Sign in to the new account in Claude" };
          },
        },
      ],
    });

  const openWindow = (account: Account): Dialog["actions"][number] => ({
    label: account.windowed ? "Show window" : "Open in new window",
    run: async () => {
      await api.openWindow(account.id);
      return { toast: account.windowed ? `Showing the ${account.name} window` : `${account.name} opened in its own window` };
    },
  });

  const askCloseWindow = (account: Account) =>
    setDialog({
      title: `Close the ${account.name} window`,
      body: "Any session still running in it stops. Its conversations stay, and the main window is not affected.",
      actions: [
        {
          label: "Close window",
          run: async () => {
            await api.closeWindow(account.id);
            return { toast: `${account.name} window closed` };
          },
        },
      ],
    });

  const rename = async (accountId: string, name: string) => {
    try {
      await api.setNickname(accountId, name);
      refresh();
    } catch (e) {
      setToast({ text: errorMessage(e), error: true });
    }
  };

  const startDrag = (e: DragEvent, session: Session) => {
    const sessions = selected.has(session.id) ? picked : [session];
    e.dataTransfer.effectAllowed = "copyMove";
    e.dataTransfer.setData("text/plain", sessions.map((s) => s.title).join("\n"));
    if (dragLabel.current) {
      dragLabel.current.textContent = sessions.length === 1 ? session.title : conversations(sessions.length);
      e.dataTransfer.setDragImage(dragLabel.current, 12, 16);
    }
    setDragged(sessions);
  };

  if (!data) {
    return (
      <main className="blank">
        {loadError ? (
          <>
            <p className="error-text">Could not read Claude's data. {loadError}</p>
            <button onClick={refresh}>Try again</button>
          </>
        ) : (
          <p className="muted">Reading conversations</p>
        )}
      </main>
    );
  }

  /** A row in the account list: opens the place, and takes conversations dropped on it. */
  const placeButton = (place: Place, className: string, children: ReactNode) => (
    <DropButton
      className={className}
      current={place === current}
      accepts={dragged.length > 0 && place !== current}
      onClick={() => view(place.key)}
      onDrop={() => {
        setDragged([]);
        askTransfer(dragged, place, ["move", "copy"]);
      }}
    >
      {children}
    </DropButton>
  );

  return (
    <>
      <div className="shell" inert={dialog !== null}>
        <nav className={`rail ${dragged.length > 0 ? "is-target" : ""}`} aria-label="Accounts">
          <h2 className="rail-title">{dragged.length > 0 ? "Drop on an account" : "Accounts"}</h2>
          <ul className="accounts">
            {accounts.map((a) => {
              const home = places.find((p) => p.account === a);
              const face = (
                <>
                  <Tile account={a} />
                  <span className="account-name" title={a.name}>{a.name}</span>
                  <span className="account-count">{a.places.reduce((n, w) => n + w.sessions.length, 0)}</span>
                  <span className={`account-meta ${a.active || a.windowed ? "is-active" : ""}`}>{statusOf(a)}</span>
                </>
              );
              return (
                <li key={a.id}>
                  {home ? placeButton(home, "account-open", face) : <div className="account-open">{face}</div>}
                  {a.places.length > 1 && (
                    <ul className="orgs">
                      {places.filter((p) => p.account === a).map((p) => (
                        <li key={p.key}>
                          {placeButton(p, "org-open", <><span>Org {shortId(p.ws.orgId)}</span><span className="account-count">{p.ws.sessions.length}</span></>)}
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              );
            })}
          </ul>
          <button className="add-account" onClick={askAddAccount}>Add account</button>
          <footer className="rail-foot">
            <span className={`claude-state ${data.claudeRunning ? "is-on" : ""}`}>
              Main window {data.claudeRunning ? "open" : "closed"}{data.active ? "" : ", signed out"}
            </span>
            <button className="text-button" onClick={refresh}>Refresh</button>
          </footer>
        </nav>

        <main className="content">
          {loadError && <p className="notice error-text">Could not refresh, so this list may be out of date. {loadError}</p>}
          {!current ? (
            <div className="blank">
              <p>No Claude Code conversations found</p>
              <p className="muted">Start one in the Code tab of the Claude desktop app, then refresh.</p>
            </div>
          ) : (
            <>
              <header className="content-head">
                <AccountTitle key={current.key} account={current.account} label={current.label} onRename={(n) => rename(current.account.id, n)} />
                <AccountActions
                  account={current.account}
                  working={working}
                  onSave={() => askSaveLogin(current.account)}
                  onSwitch={() => askSwitch(current.account)}
                  onOpen={() => run(openWindow(current.account))}
                  onClose={() => askCloseWindow(current.account)}
                />
              </header>
              <div className="toolbar">
                <input className="search" type="search" aria-label="Search by title or folder" placeholder="Search title or folder" value={query} onChange={(e) => setQuery(e.target.value)} />
              </div>

              {current.ws.unreadable.length > 0 && (
                <p className="notice warning">
                  {current.ws.unreadable.length} session file(s) could not be read: {current.ws.unreadable.join("; ")}
                </p>
              )}

              {visible.length === 0 ? (
                <div className="blank">
                  <p>{q ? `Nothing here matches "${query.trim()}"` : `${current.label} has no conversations yet`}</p>
                  {!q && <p className="muted">Open another account, select conversations, and send them here.</p>}
                </div>
              ) : (
                <>
                  <label className="row list-head">
                    <input
                      type="checkbox"
                      checked={pickedVisible === visible.length}
                      ref={(el) => {
                        if (el) el.indeterminate = pickedVisible > 0 && pickedVisible < visible.length;
                      }}
                      onChange={toggleAll}
                    />
                    <span>Select all {visible.length}</span>
                    <span>Folder</span>
                    <span className="row-time">Last active</span>
                  </label>
                  <ul className="sessions">
                    {visible.map((s) => (
                      <li
                        key={s.id}
                        className={`row session ${selected.has(s.id) ? "is-selected" : ""}`}
                        draggable={targets.length > 0}
                        onDragStart={(e) => startDrag(e, s)}
                        onDragEnd={() => setDragged([])}
                        onClick={(e) => toggle(s, e)}
                      >
                        {/* The row's click handler does the work, so Shift-click and Space both reach it. */}
                        <input type="checkbox" aria-label={s.title} checked={selected.has(s.id)} onChange={() => {}} />
                        <span className="session-title" title={s.title}>
                          <span>{s.title}</span>
                          {s.archived && <small>Archived</small>}
                          {!s.hasTranscript && <small className="warning" title="Its transcript is not in ~/.claude/projects, so it may not copy">No transcript</small>}
                        </span>
                        <span className="session-folder" title={s.cwd}>{folderName(s.cwd)}</span>
                        <span className="row-time">{timeAgo(s.lastActivityAt)}</span>
                      </li>
                    ))}
                  </ul>
                </>
              )}

              {picked.length > 0 && (
                <div className="send-bar" role="region" aria-label="Selected conversations">
                  <span className="send-count" aria-live="polite">
                    {picked.length} selected{hidden > 0 && <span className="muted">, {hidden} hidden by search</span>}
                  </span>
                  <button className="text-button" onClick={clearSelection}>Clear</button>
                  {target ? (
                    <div className="send-to">
                      <label>
                        <span className="muted">Send to</span>
                        <select aria-label="Send to" value={target.key} onChange={(e) => setTargetKey(e.target.value)}>
                          {targets.map((t) => <option key={t.key} value={t.key}>{t.label}</option>)}
                        </select>
                      </label>
                      <button onClick={() => askTransfer(picked, target, ["move"])}>Move</button>
                      <button className="primary" onClick={() => askTransfer(picked, target, ["copy"])}>Copy</button>
                    </div>
                  ) : (
                    <span className="send-to muted">Add another account to send these to</span>
                  )}
                </div>
              )}
            </>
          )}
        </main>
      </div>

      <div className="drag-label" ref={dragLabel} aria-hidden="true" />
      <DialogView dialog={dialog} working={working} onClose={() => !working && setDialog(null)} onRun={run} />
      <ToastView toast={toast} />
    </>
  );
}

/** The coloured initial that stands for an account everywhere. The hue comes from its id, so it never changes. */
function Tile({ account }: { account: Account }) {
  const hue = parseInt(account.id.slice(0, 4), 16) % 360;
  return (
    <span className="tile" style={{ "--hue": hue } as CSSProperties} aria-hidden="true">
      {account.name.replace(/^Account /, "").charAt(0).toUpperCase()}
    </span>
  );
}

function DropButton({ className, current, accepts, onClick, onDrop, children }: {
  className: string;
  current: boolean;
  accepts: boolean;
  onClick: () => void;
  onDrop: () => void;
  children: ReactNode;
}) {
  const [over, setOver] = useState(false);
  return (
    <button
      className={`${className} ${accepts ? "accepts" : ""} ${accepts && over ? "is-over" : ""}`}
      aria-current={current || undefined}
      onClick={onClick}
      onDragOver={(e) => {
        if (!accepts) return;
        e.preventDefault(); // marks this as a valid drop target
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        if (accepts) onDrop();
      }}
    >
      {children}
    </button>
  );
}

function AccountTitle({ account, label, onRename }: { account: Account; label: string; onRename: (name: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const cancelled = useRef(false);

  // A made-up name like "Account 1a2b3c4d" is not worth editing, so start empty.
  const initial = account.name === `Account ${shortId(account.id)}` ? "" : account.name;

  if (draft !== null) {
    return (
      <form className="account-title" onSubmit={(e) => { e.preventDefault(); (document.activeElement as HTMLElement).blur(); }}>
        <Tile account={account} />
        <input
          className="rename"
          aria-label="Account name"
          placeholder="Work, or work@example.com"
          autoFocus
          onFocus={(e) => e.target.select()}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.stopPropagation();
            cancelled.current = true;
            e.currentTarget.blur();
          }}
          onBlur={() => {
            if (!cancelled.current && draft.trim() !== initial) onRename(draft);
            cancelled.current = false;
            setDraft(null);
          }}
        />
      </form>
    );
  }
  return (
    <div className="account-title">
      <Tile account={account} />
      <div className="account-heading">
        <div className="account-name-row">
          <h1 title={label}>{label}</h1>
          <button className="rename-button" onClick={() => setDraft(initial)}>Rename</button>
        </div>
        <p className={account.active || account.windowed ? "is-active" : ""}>{statusOf(account)}</p>
      </div>
    </div>
  );
}

/** What can be done with an account depends on where it is open. */
function AccountActions({ account, working, onSave, onSwitch, onOpen, onClose }: {
  account: Account;
  working: string | null;
  onSave: () => void;
  onSwitch: () => void;
  onOpen: () => void;
  onClose: () => void;
}) {
  if (account.active) return <button onClick={onSave}>Save login</button>;
  if (!account.snapshot) return <p className="action-hint">Use Add account to sign in to it once. Then it can open here.</p>;
  return (
    <div className="account-actions">
      {account.windowed ? <button onClick={onClose}>Close window</button> : <button onClick={onSwitch}>Switch main window</button>}
      <button className="strong" disabled={working !== null} onClick={onOpen}>
        {account.windowed ? "Show window" : working === "Open in new window" ? "Opening" : "Open in new window"}
      </button>
    </div>
  );
}

const DIALOG_CLOSE_MS = 150;

/** Confirm or result dialog (transitions.dev "modal open / close"). Keeps the last content while it animates out. */
function DialogView({ dialog, working, onClose, onRun }: {
  dialog: Dialog | null;
  working: string | null;
  onClose: () => void;
  onRun: (action: Dialog["actions"][number]) => void;
}) {
  const [shown, setShown] = useState<Dialog | null>(null);
  const [phase, setPhase] = useState<"open" | "closing" | "closed">("closed");
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (dialog) {
      setShown(dialog);
      // Next frame, so the element is painted at its pre-open scale before the class flips.
      const raf = requestAnimationFrame(() => setPhase("open"));
      return () => cancelAnimationFrame(raf);
    }
    setPhase((p) => (p === "closed" ? p : "closing"));
    const t = setTimeout(() => setPhase("closed"), DIALOG_CLOSE_MS);
    return () => clearTimeout(t);
  }, [dialog]);

  // Focus moves in once the box exists, so Escape and Tab start from the dialog.
  useEffect(() => {
    if (phase === "open") box.current?.focus();
  }, [phase, shown]);

  if (!shown || (phase === "closed" && !dialog)) return null;
  return (
    <div className={`backdrop ${phase === "open" ? "is-open" : ""}`} onClick={onClose} onKeyDown={(e) => e.key === "Escape" && onClose()}>
      <div
        ref={box}
        tabIndex={-1}
        className={`t-modal dialog ${phase === "open" ? "is-open" : phase === "closing" ? "is-closing" : ""}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby="dialog-title"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="dialog-title">{shown.title}</h2>
        {shown.items && (
          <ul className="dialog-items">
            {shown.items.map((item, i) => (
              <li key={i}>
                <span>{item.text}</span>
                {item.note && <small className="error-text">{item.note}</small>}
              </li>
            ))}
          </ul>
        )}
        <p>{shown.body}</p>
        <div className="dialog-actions">
          <button onClick={onClose} disabled={working !== null}>{shown.actions.length > 0 ? "Cancel" : "Close"}</button>
          {shown.actions.map((action, i) => (
            <button key={action.label} className={i === shown.actions.length - 1 ? "primary" : ""} disabled={working !== null} onClick={() => onRun(action)}>
              {working === action.label ? <span className="t-shimmer" data-text="Working">Working</span> : action.label}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

const TOAST_VISIBLE_MS = 3500;

/** Bottom toast (transitions.dev "toast open / close"). Errors stay twice as long. */
function ToastView({ toast }: { toast: Toast | null }) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!toast) return;
    const raf = requestAnimationFrame(() => setOpen(true));
    const hide = setTimeout(() => setOpen(false), toast.error ? TOAST_VISIBLE_MS * 2 : TOAST_VISIBLE_MS);
    return () => {
      cancelAnimationFrame(raf);
      clearTimeout(hide);
      setOpen(false);
    };
  }, [toast]);
  return (
    <div className={`t-toast toast ${toast?.error ? "toast-error" : ""} ${open ? "is-open" : ""}`} role="status">
      {toast?.text}
    </div>
  );
}
