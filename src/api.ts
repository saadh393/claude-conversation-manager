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
}

export interface Overview {
  workspaces: WorkspaceListing[];
  activeAccount: string | null;
  snapshots: Snapshot[];
  nicknames: Record<string, string>;
  claudeRunning: boolean;
}

export type TransferMode = "copy" | "move";

/** Shape of every error the Rust side returns (see src-tauri/src/error.rs). */
export interface AppError {
  kind: "not_found" | "conflict" | "invalid" | "process" | "unsupported" | "busy" | "io" | "json";
  message: string;
}

export function errorMessage(e: unknown): string {
  if (e && typeof e === "object" && "message" in e) return String((e as AppError).message);
  return String(e);
}

export const api = {
  overview: () => invoke<Overview>("overview"),
  setNickname: (accountId: string, nickname: string) =>
    invoke<void>("set_nickname", { accountId, nickname }),
  transfer: (from: Workspace, sessionId: string, to: Workspace, mode: TransferMode) =>
    invoke<string>("transfer", {
      from: { accountId: from.accountId, orgId: from.orgId },
      sessionId,
      to: { accountId: to.accountId, orgId: to.orgId },
      mode,
    }),
  saveLogin: () => invoke<Snapshot>("save_login"),
  switchAccount: (accountId: string) => invoke<void>("switch_account", { accountId }),
};
