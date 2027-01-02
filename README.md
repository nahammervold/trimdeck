# Trimdeck

A calm, GPU-accelerated native terminal workspace app built in **Pure Rust** (`GPUI` + `alacritty_terminal` + `portable-pty`).

Trimdeck enforces one simple layout rule: **workspaces in the sidebar, tabs across the top, zero split-pane clutter**.

---

## Features

- **Workspaces, Groups & Identity**: Organize shells into color- and icon-coded workspaces in a collapsible left sidebar, group workspaces under collapsible named sections (drag to group/ungroup, double-click to rename), and click any workspace's badge to customize its accent color and icon. Every tab keeps its underlying PTY and scrollback live in memory while you switch.
- **GPU-Accelerated Terminal Rendering**: Powered by `gpui` (Metal on macOS, Vulkan on Linux) and `alacritty_terminal` for crisp monospace rendering, 256-color / truecolor support, mouse selection, scrollback, and clipboard copy/paste.
- **Drag-and-Drop & Inline Rename**: Reorder workspaces and tabs by dragging (including moving tabs between workspaces), and double-click any workspace or tab to rename it inline.
- **Session & Coding-Agent Persistence**: Automatically saves workspaces, tabs, custom titles, and working directories to `session.json` (atomically written) and restores them on relaunch. If a tab is running an interactive coding agent (`agy`, `claude`, `codex`, or `gemini`), Trimdeck detects it and automatically resumes the session on reload.
- **Agent & Terminal Notifications**: Streams raw PTY output through an OSC/BEL scanner (`OSC 7` CWD, `OSC 9` / `99` / `777` notifications, and `BEL`) to surface unread badges on inactive workspaces and tabs, with one-shortcut jump (`⌘⇧U`) to the latest alert and rate-limited native OS desktop notifications when unfocused.
- **Live Git Context, Quick Branch Copy & Inspector Modal (`⌘G`)**: Polls Git branch and dirty state (`main*`, detached `@hash`) in the background (with `--no-optional-locks`) and displays it in both the workspace sidebar and bottom status bar. Click the status-bar branch label to copy the branch name (or bare commit hash on detached `HEAD`), or press `⌘G` / click the graph button (`⑂`) to open the read-only **Git Inspector modal** with a focused multi-ref commit graph, base-branch switcher, and side-by-side diff viewer (`Branch vs Base`, `Working Tree`, and individual `Commit` diffs).
- **Zsh Shell Integration**: Includes `scripts/shell-integration.zsh` for instant `OSC 7` working-directory updates and automatic `OSC 9` completion alerts for long-running commands.
- **Per-Tab Workflow & Checklist Drawer (`⌘⇧L`)**: Collapsible right-hand rail per tab with checkable & runnable steps, Paste Only vs. Run Immediately modes (per-step or workflow default), `⌘⇧R` run-next-step, tab progress pills, inline step creation, and editable TOML configs (`workflows.toml` global + `.trimdeck/workflows.toml` per-repo overrides that auto-reload on save).
- **Command Palette & Preferences (`⌘P` / `⌘,`)**: Fuzzy switcher for workspaces, tabs, workflow templates, and actions; live-updating `preferences.json` UI for color themes (`Obsidian`, `Nord`, `Tokyo Night`, `Catppuccin`, `Daylight`), font family/size, default shell override, `⌥+Click` shell cursor repositioning (matching macOS Terminal.app), `⌘+Click` URL opening, and busy-tab close confirmation.
- **Native macOS `.app` Bundling**: Includes a helper script (`scripts/bundle-macos.sh`) to generate `AppIcon.icns` from `assets/AppIcon.png` and package a standalone `Trimdeck.app` with native menus, Dock icon, and `⌘` shortcuts.

---

## Keyboard Shortcuts (macOS)

| Shortcut | Action |
| :--- | :--- |
| `⌘N` | New Workspace |
| `⌘T` | New Terminal Tab in active workspace |
| `⌘W` | Close active Terminal Tab |
| `⌘1` – `⌘9` | Jump to Workspace 1–9 |
| `⌃⌘[` / `⌃⌘]` | Previous / Next Workspace |
| `⌘⇧[` / `⌘⇧]` | Previous / Next Tab |
| `⌘⇧U` | Jump to latest unread notification |
| `⌘B` | Toggle Workspace Sidebar |
| `⌘G` | Toggle Git Inspector Modal |
| `⌘⇧L` | Toggle Per-Tab Workflow Drawer |
| `⌘⇧R` | Run / Paste Next Workflow Step |
| `⌘P` / `⌘⇧P` | Open Fuzzy Command Palette |
| `⌘,` | Open Preferences |
| `⌘+Click` | Open `http://` or `https://` URL under cursor |
| `⌥+Click` | Reposition shell cursor at clicked column (Terminal.app behavior) |
| `⌘C` / `⌘V` | Copy selection / Paste clipboard |
| `⌘K` | Clear terminal scrollback |
| `⌘Q` | Quit Trimdeck |

---

## Usage Tips

- **Move a tab between workspaces**: Drag any tab from the top tab bar and drop it onto a workspace row in the left sidebar.
- **Reorder & group**: Drag tabs to reorder them in the tab bar, or drag workspaces in the sidebar to reorder, group under a section header, or ungroup.
- **Inline rename**: Double-click any workspace, workspace group header, or tab to rename it inline (`Enter` to confirm, `Esc` to cancel).
- **Customize workspace badge**: Click a workspace's icon/color badge in the sidebar to pick a custom accent color and icon.
- **Copy Git branch & inspect diffs**: Click `git: <branch>` in the bottom status bar to copy the branch name (or run **Copy Git Branch Name** from the Command Palette). Click the `⑂` icon next to it (or press `⌘G`) to open the Git Inspector, view local feature branches alongside your base branch, switch comparison modes (**Branch vs Base**, **Working Tree** including untracked files, or click/arrow through commits), pick files from the vertical changed-files sidebar, toggle the **Commits** and **Files** columns (`«` or header toggles) to expand the diff view, change the base branch from the header dropdown, and refresh on demand with `↻`.

---

## Getting Started

### Prerequisites

- **Rust** (Edition 2024 / `cargo`)
- **macOS**: Xcode Command Line Tools (GPUI uses Metal with runtime shaders enabled)
- **Linux (Fedora)**: Wayland/X11, `libxkbcommon`, `fontconfig`, `freetype`, `vulkan-loader`, `dbus`, and `openssl` dev headers (auto-installed by `./scripts/install-linux.sh`)

### Setup

Check prerequisites and fetch locked Cargo dependencies (safe to re-run):

```bash
./scripts/setup.sh
```

### Run in Development

```bash
cargo run
```

### Build & Launch as a macOS `.app` Bundle

Bundling as `Trimdeck.app` enables native macOS activation, Dock icon, menu bar integration, and clean `⌘` shortcut handling:

```bash
# Debug bundle (fast iteration)
./scripts/bundle-macos.sh
open Trimdeck.app

# Release bundle (optimized)
./scripts/bundle-macos.sh release
open Trimdeck.app
```

### Build & Install on Fedora / Linux

`scripts/install-linux.sh` is idempotent: it installs missing Fedora `dnf` build dependencies, compiles Trimdeck in release mode, and installs the binary + `.desktop` launcher into `~/.local`:

```bash
./scripts/install-linux.sh
trimdeck
```

On Linux, shortcuts use `Ctrl+Shift+*` (e.g. `Ctrl+Shift+T` new tab, `Ctrl+Shift+W` close tab, `Ctrl+Shift+C`/`V` copy/paste, `Ctrl+Shift+G` Git Inspector, `Ctrl+Shift+P` command palette, `Alt+1`–`Alt+9` switch workspace, and `Ctrl+Click` to open URLs).

### Optional: Zsh Shell Integration

Source `scripts/shell-integration.zsh` in your `~/.zshrc` for instant `OSC 7` CWD tracking and automatic `OSC 9` completion alerts for long-running commands (only activates inside interactive Trimdeck terminals):

```zsh
# Optional: customize threshold in seconds (default: 15, set 0 to disable)
export TRIMDECK_NOTIFY_THRESHOLD=15
source /path/to/trimdeck/scripts/shell-integration.zsh
```

### Run Tests & Checks

```bash
./scripts/test.sh
```

---

## Workflows Configuration (`workflows.toml`)

Trimdeck loads reusable workflow templates from two locations and merges them automatically (repo workflows override global ones with the same name):

- **Global**: `~/Library/Application Support/dev.trimdeck.Trimdeck/workflows.toml` (macOS) / `~/.local/share/trimdeck/workflows.toml` (Linux)
- **Per-repo (optional)**: `.trimdeck/workflows.toml` in the active tab's Git repository

```toml
[[workflows]]
name = "PR Ship Checklist"
default_mode = "paste" # "paste" (safe default) or "run" (presses Enter)

[[workflows.steps]]
title = "Check git status"
command = "git status -s"
mode = "run"

[[workflows.steps]]
title = "Run test suite"
command = "cargo test"
```

Changes saved in your editor reload automatically when Trimdeck regains focus (or via `↻` in the drawer).

---

## Session Persistence

Trimdeck stores session state in the standard OS application data directory via the `directories` crate:

- **macOS**: `~/Library/Application Support/dev.trimdeck.Trimdeck/session.json`
- **Linux**: `~/.local/share/trimdeck/session.json`

Working directories are tracked via `OSC 7` escape sequences with an OS-level fallback (`lsof` on macOS, `/proc/<pid>/cwd` on Linux). Active interactive CLI agent sessions (`agy`, `claude`, `codex`, `gemini`) are detected from the shell's process tree and saved as resume commands so your agent conversations pick right back up after a reload.

---

## Project Structure

```text
trimdeck/
├── .github/
│   └── workflows/
│       └── ci.yml             # GitHub Actions CI (macOS & Fedora checks, tests, builds)
├── Cargo.toml
├── assets/
│   └── AppIcon.png            # Source app icon (converted to .icns during bundling)
├── scripts/
│   ├── setup.sh               # Idempotent tool/dependency check and locked cargo fetch
│   ├── test.sh                # Shell syntax, fmt check, clippy, and unit tests (mirrors CI)
│   ├── bundle-macos.sh        # Builds binary, generates AppIcon.icns, creates Trimdeck.app
│   ├── install-linux.sh       # Fedora/Linux dependency install, release build, desktop entry
│   └── shell-integration.zsh  # Zsh hooks for OSC 7 CWD & OSC 9 long-command notifications
└── src/
    ├── main.rs                # GPUI app bootstrap, native menus, window creation
    ├── actions.rs             # GPUI keyboard action definitions & bindings
    ├── theme.rs               # Color palette & UI styling tokens
    ├── models/
    │   ├── context.rs         # Live workspace context models (GitStatus)
    │   ├── workflow.rs        # Per-tab workflow checklists & TOML template models
    │   ├── workspace.rs       # Workspace, WorkspaceGroup, WorkspaceColor, WorkspaceIcon
    │   └── tab.rs             # TabMetadata, TabId, compact CWD formatting
    ├── terminal/
    │   ├── session.rs         # portable-pty lifecycle, alacritty_terminal grid, input writer
    │   ├── osc.rs             # Streaming byte-level OSC 7/9/99/777 & BEL scanner
    │   ├── keys.rs            # Key event to VT escape sequence translation
    │   ├── colors.rs          # Terminal ANSI / 256 / truecolor palette mapping
    │   └── view.rs            # GPUI TerminalView (rendering, selection, scroll, mouse)
    ├── services/
    │   ├── context_monitor.rs # Background Git status inspection (--porcelain=v2)
    │   ├── git_diff.rs        # Read-only unified-to-side-by-side Git diff parser
    │   ├── git_graph.rs       # Focused multi-ref Git commit graph & lane layout
    │   ├── notifications.rs   # Native desktop notifications with per-tab throttling
    │   ├── persistence.rs     # Atomic JSON save/load for session.json
    │   ├── platform.rs        # OS-specific CWD lookup, busy-tab check, & agent resume
    │   ├── preferences.rs     # Atomic JSON save/load for preferences.json
    │   └── workflows.rs       # Global & repo workflows.toml loader, merger, and saver
    └── ui/
        ├── command_palette.rs # Fuzzy Command Palette modal (⌘P)
        ├── git_modal.rs       # Read-only Git Inspector modal (graph + side-by-side diff)
        ├── main_window.rs     # Root window state, drag-and-drop, rename, event loop
        ├── preferences_modal.rs # Preferences modal (⌘,) & busy-tab close confirm dialog
        ├── sidebar.rs         # Workspace list, unread alerts, shortcut hints
        ├── tab_bar.rs         # Top tab strip, workflow progress pills & toggles
        ├── workflow_drawer.rs # Collapsible right-hand per-tab workflow & template drawer
        ├── status_bar.rs      # Bottom strip (workspace, CWD, grid size, alerts)
        └── tooltip.rs         # Hover tooltips with shortcut badges
```
