<div align="center">

<img src="docs/icon.png" width="128" alt="Claude Conversation Manager icon" />

# Claude Conversation Manager

**Move Claude Code conversations between accounts, switch accounts in one click, or run two accounts side by side.**

A small desktop app for people who use two or more accounts in the Claude desktop app's Code tab.

[![Release](https://img.shields.io/github/v/release/saadh393/claude-conversation-manager?style=flat-square)](https://github.com/saadh393/claude-conversation-manager/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/saadh393/claude-conversation-manager/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/saadh393/claude-conversation-manager/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey?style=flat-square)
[![PRs welcome](https://img.shields.io/badge/PRs-welcome-brightgreen?style=flat-square)](CONTRIBUTING.md)

[Download](https://github.com/saadh393/claude-conversation-manager/releases/latest) · [How it works](#how-it-works) · [Contributing](#contributing)

<img src="docs/screenshots/main.png" alt="Main window with the account list on the left and conversations on the right" width="820" />

</div>

---

## Why?

The Claude desktop app keeps each account's Code conversations in a separate list. Switch accounts and your work disappears from view, and every switch means signing in with Google again.

Claude Conversation Manager fixes both:

| Problem | What the app does |
| --- | --- |
| A conversation is stuck in the other account | **Copy** or **Move** it to the account you're using now |
| Switching accounts means signing in again | **Add account** once per account, then **Switch main window** with one click |
| Only one account can be open at a time | **Open in new window** runs another account next to the main one |

## Features

- **Any number of accounts.** Every account sits in one list with its conversations, with search by title or folder. An account with no conversations yet can still receive them.
- **One or many at once.** Tick conversations (Shift-click for a range), then pick an account, or drag them onto it. If one fails, the rest still go through and you see which failed and why.
- **Copy or Move.** Copy makes an independent duplicate, so both accounts can keep working on it without mixing history. Move transfers it and keeps its archived state.
- **One-click account switching.** Saves each account's sign-in on your machine and swaps it in, with no Google sign-in. The current login is always saved right before switching.
- **Several accounts at the same time.** Open any saved account in its own Claude window, already signed in and with its own conversations, while the main window keeps working.
- **Safe by design.** Claude is quit before any file changes and reopened afterwards. Every Move is backed up first.
- **Nicknames.** Label accounts (e.g. *Work*, *Personal*) instead of reading IDs.
- **Light and dark mode.** Follows your system theme.
- **Tiny.** About 4 MB, built with [Tauri](https://tauri.app) (Rust + React).

<table>
  <tr>
    <td><img src="docs/screenshots/copy-dialog.png" alt="Copy confirmation dialog" /></td>
    <td><img src="docs/screenshots/switch-dialog.png" alt="Switch account confirmation dialog" /></td>
  </tr>
  <tr>
    <td align="center"><sub>Copy several conversations to another account</sub></td>
    <td align="center"><sub>Switch accounts without signing in again</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/search.png" alt="Searching conversations" /></td>
    <td><img src="docs/screenshots/main-light.png" alt="Light mode" /></td>
  </tr>
  <tr>
    <td align="center"><sub>Search by title or project folder</sub></td>
    <td align="center"><sub>Light mode</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/own-window.png" alt="An account open in its own window" /></td>
  </tr>
  <tr>
    <td align="center" colspan="2"><sub>A second account, open next to the main window</sub></td>
  </tr>
</table>

## Install

Download the latest build from the **[Releases page](https://github.com/saadh393/claude-conversation-manager/releases/latest)**.

| Platform | File |
| --- | --- |
| macOS (Apple Silicon) | `Claude.Conversation.Manager_<version>_aarch64.dmg` |
| macOS (Intel) | `Claude.Conversation.Manager_<version>_x64.dmg` |
| Windows 10/11 | `Claude.Conversation.Manager_<version>_x64-setup.exe` |

> [!NOTE]
> The builds are not code-signed yet.
> **macOS:** if it says the app "is damaged" or "can't be opened", run `xattr -cr "/Applications/Claude Conversation Manager.app"` once.
> **Windows:** on the SmartScreen prompt, click *More info → Run anyway*.

## Usage

### Transfer conversations

1. Pick the account the conversations are in.
2. Tick one or more, choose the account under **Send to**, then click **Copy** or **Move**. You can also drag them onto an account.
3. Confirm. Claude quits, the conversations are transferred, and Claude reopens. Switch to the other account to see them.

### Set up one-click switching

1. While signed in to your first account, click **Add account**. Its login is saved and Claude opens on the sign-in screen.
2. Sign in to the next account. Repeat for as many accounts as you have.
3. From now on, pick an account and click **Switch main window**. The current login is saved first, so tokens stay fresh.

Avoid **Sign out** inside Claude: it can cancel the login this app saved. Use **Rename** to give an account a nickname.

### Run two accounts at once

1. Save each account's login once, as above.
2. Pick an account that is not in the main window and click **Open in new window**. A second Claude opens, signed in to it.
3. Use **Show window** to bring it to the front and **Close window** when you are done.

An account can be open in one place at a time, so close its window before you switch the main window to it. Sign in to new accounts in the main window only: with two windows open, the browser may hand the sign-in to the wrong one.

> [!NOTE]
> This uses Claude's `--user-data-dir` launch option, which Anthropic does not document as a feature. It works with today's app, but an update could change that. It has been tested on macOS; the Windows version compiles and follows the same steps but still needs testing on a real PC.

## How it works

The Claude desktop app keeps a small metadata file for each Code conversation, in one folder per account. The full transcript lives in Claude Code's own folder, which every account shares:

```text
<Claude data>/claude-code-sessions/<accountId>/<orgId>/local_<id>.json   ← per-account list entry
~/.claude/projects/<project>/<cliSessionId>.jsonl                        ← the transcript itself
```

| Action | What happens |
| --- | --- |
| **Copy** | Duplicates the transcript under a new ID and writes a new list entry into the target account. The original is untouched. |
| **Move** | Backs up the affected files, then moves the list entry to the target account. Archived state comes along. |
| **Save login** | Copies Claude's sign-in storage (cookies, local storage, the encrypted token entries in `config.json`) into the app's own data folder. |
| **Switch** | Saves the current account's login, then restores the target account's. If that fails, the current login is put back. If Claude is signed out, there is nothing to save and the existing saved login is kept. |
| **Add account** | Saves the current account's login, clears it from Claude, and opens the sign-in screen. |
| **Open in new window** | Starts another Claude with its own data folder, filled with that account's saved login. Its conversation list is a link to the main one, so nothing is duplicated. The newest login is saved back when you close the window or switch to the account. |

`<Claude data>` is `~/Library/Application Support/Claude` on macOS. On Windows it is `%APPDATA%\Claude`, or a folder of the Claude package under `%LOCALAPPDATA%`; the app finds the one in use.

### Where the app keeps its own data

| | macOS | Windows |
| --- | --- | --- |
| Saved logins, backups, nicknames | `~/Library/Application Support/com.sadh.ccm/` | `%APPDATA%\com.sadh.ccm\` |
| Account windows | `windows/` in the same folder | `%USERPROFILE%\.claude-conversation-manager\` |

> [!WARNING]
> Saved logins and account windows contain live sign-in tokens. They are encrypted with your machine's key (Keychain / DPAPI), so they only work on the computer that saved them. Never share those folders.

## FAQ

<details>
<summary><b>Is this official?</b></summary>

No. It's an independent open-source tool and isn't affiliated with or endorsed by Anthropic. It relies on how the Claude desktop app stores data today, so a Claude update could break it. Please [open an issue](https://github.com/saadh393/claude-conversation-manager/issues) if that happens.
</details>

<details>
<summary><b>Does it send any data anywhere?</b></summary>

No. Everything happens on your computer. The app makes no network requests.
</details>

<details>
<summary><b>Why does Claude quit and reopen?</b></summary>

Claude rewrites these files while it runs, so a change made while it's open could be overwritten. Quitting first makes the transfer reliable.
</details>

<details>
<summary><b>How do I undo a Move?</b></summary>

Move it back with the app. Each Move also leaves a backup in the app's data folder under `backups/`.
</details>

<details>
<summary><b>Linux?</b></summary>

Not yet. Linux support is a great first contribution!
</details>

## Build from source

```bash
git clone https://github.com/saadh393/claude-conversation-manager.git
cd claude-conversation-manager
pnpm install
pnpm tauri dev     # development
pnpm tauri build   # release build in src-tauri/target/release/bundle
```

Requires Node.js 20+, pnpm 10, Rust stable and the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

## Contributing

**Contributions are very welcome!** Whether it's a bug fix, Linux support, a new feature or a typo, pull requests are the best way to make this better for everyone.

1. Check the [open issues](https://github.com/saadh393/claude-conversation-manager/issues) or [suggest a feature](https://github.com/saadh393/claude-conversation-manager/issues/new?template=feature_request.yml).
2. Read the **[contributing guide](CONTRIBUTING.md)**: setup, project layout and ground rules.
3. Fork, branch, and open a pull request. CI checks it on macOS and Windows.

Some ideas to get started: Linux support, restoring backups from the UI, code signing, automatic account email detection.

## License

[MIT](LICENSE) © 2026 saadh393

<sub>Claude is a trademark of Anthropic. This project is not affiliated with Anthropic.</sub>
