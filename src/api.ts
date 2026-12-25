import { invoke } from "@tauri-apps/api/core";

export interface Workspace {
  accountId: string;
  orgId: string;
}

export interface Session {
  id: string;
  title: string;
  cwd: string;
  createdAt: number;
  lastActivityAt: number;
  archived: boolean;
  hasTranscript: boolean;
}

export interface WorkspaceListing extends Workspace {
  sessions: Session[];
  unreadable: string[];
}

export interface Snapshot {
  accountId: string;
  savedAt: number;
  orgId: string | null;
}

export interface ActiveLogin {
  accountId: string;
  orgId: string | null;
}

export interface Overview {
  workspaces: WorkspaceListing[];
  /** null while Claude is signed out. */
  active: ActiveLogin | null;
  snapshots: Snapshot[];
  nicknames: Record<string, string>;
  /** The main Claude app, not counting account windows. */
  claudeRunning: boolean;
  /** Accounts open in their own Claude window right now. */
  openWindows: string[];
}

export type TransferMode = "copy" | "move";

/** Shape of every error the Rust side returns (see src-tauri/src/error.rs). */
export interface AppError {
  kind: "not_found" | "conflict" | "invalid" | "process" | "unsupported" | "busy" | "io" | "json";
  message: string;
}

export interface TransferReport {
  done: string[];
  failed: { sessionId: string; error: AppError }[];
}

export function errorMessage(e: unknown): string {
  if (e && typeof e === "object" && "message" in e) return String((e as AppError).message);
  return String(e);
}

export const api = {
  overview: () => invoke<Overview>("overview"),
  setNickname: (accountId: string, nickname: string) =>
    invoke<void>("set_nickname", { accountId, nickname }),
  transfer: (from: Workspace, sessionIds: string[], to: Workspace, mode: TransferMode) =>
    invoke<TransferReport>("transfer", {
      from: { accountId: from.accountId, orgId: from.orgId },
      sessionIds,
      to: { accountId: to.accountId, orgId: to.orgId },
      mode,
    }),
  saveLogin: () => invoke<Snapshot>("save_login"),
  switchAccount: (accountId: string) => invoke<void>("switch_account", { accountId }),
  addAccount: () => invoke<void>("add_account"),
  openWindow: (accountId: string) => invoke<void>("open_window", { accountId }),
  closeWindow: (accountId: string) => invoke<void>("close_window", { accountId }),
};
