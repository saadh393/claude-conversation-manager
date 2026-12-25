# Contributing

Thanks for helping improve Claude Conversation Manager! Bug fixes, new features, Linux support, docs and UI polish are all welcome.

## Quick start

Prerequisites: [Node.js](https://nodejs.org) 20+, [pnpm](https://pnpm.io) 10, [Rust](https://rustup.rs) stable, and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your OS.

```bash
git clone https://github.com/saadh393/claude-conversation-manager.git
cd claude-conversation-manager
pnpm install
pnpm tauri dev      # run the app with hot reload
pnpm test           # Rust end-to-end tests (fake HOME, never touches real data)
pnpm test -- --ignored   # macOS: also opens and closes a real, signed-out second Claude window
```

## Project layout

| Path | What lives there |
| --- | --- |
| `src/App.tsx` | The whole UI: account list, conversation list, confirm dialog, toasts |
| `src/api.ts` | Typed wrappers around the Rust commands |
| `src-tauri/src/sessions.rs` | Listing sessions, copy and move between accounts |
| `src-tauri/src/snapshot.rs` | Saving and swapping login snapshots, and preparing account windows |
| `src-tauri/src/claude.rs` | Claude desktop paths, and finding, opening and quitting each running copy per OS |
| `src-tauri/src/tests.rs` | End-to-end test against a fake Claude folder |

## Ground rules

1. **Never write to Claude's files while Claude is running.** Wrap every change in `claude::with_closed`, naming every copy of Claude (main and account windows) that uses them.
2. **Back up before you modify.** Anything that changes or removes an existing file goes through a backup first.
3. **Fail loud.** Return a typed `AppError`; never swallow an error or return a bare string.
4. **Keep it small.** Prefer the least code that fully solves the problem; no new dependency without a reason.
5. **Test it.** Extend `tests.rs` for new file operations. Do not test against your real Claude data.

## Pull requests

1. Fork the repo and create a branch from `main` (`feat/...`, `fix/...`).
2. Make your change; run `pnpm build` and `pnpm test` locally.
3. Open a pull request and fill in the template. CI runs the build, tests and Clippy on macOS and Windows.
4. Include a screenshot or short clip for UI changes.

Not sure if an idea fits? Open an issue first and let's talk it through.

## Ideas we'd love help with

- Linux support (`~/.config/Claude`, process control)
- Windows testing and polish (account windows, tray behavior, install paths)
- Code signing and notarization in the release workflow
- Restoring a move from its backup inside the app
- Detecting the account email to label accounts automatically
