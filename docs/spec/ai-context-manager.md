# Functional Specification: AI Context Manager

**Canonical vocabulary:** See [CONTEXT.md](../../CONTEXT.md).

## 1. Purpose & Scope

The AI Context Manager turns Velocitty from a flat tab-based terminal emulator into a context-aware workspace host for multi-hub engineering environments (such as `~/Projects/Workspace` and `~/Projects/Personal`). It adds a collapsible left sidebar for browsing **AI Contexts**, filtering **Context Sessions**, managing **Context Files** and **Sub-Repositories**, and launching **Skills** via selectable **Agent Profiles** in **No Gatilho** or **Immediate** **Trigger Modes**.

## 2. Context Roots & CLI Configuration

### 2.1 Default Roots
On first launch (when no persisted config exists), the AI Context Manager initializes with:
1. `~/Projects/Workspace` — auto-detected `hub_mode`, `enabled: true`
2. `~/Projects/Personal` — `hub_mode: false`, `enabled: false` (or `enabled: true` if no `Workspace` root exists)

### 2.2 CLI Flags (`--contexts-root`, `--context`, `--agent`)
Velocitty supports three session-scoped CLI flags in `src/main.rs` without mutating persisted user config:

1. **`--contexts-root <path>` / `--contexts-root=<path>` (repeatable):**
   - Resolves relative paths against `std::env::current_dir()` (fallback `home_dir()`), matching `-d`/`--working-directory`.
   - Adds/overrides active roots for the running session without modifying `ai_contexts.json`.
   - Auto-enables `hub_mode: true` when at least one direct non-excluded child directory matches `*-Hub`; otherwise `hub_mode: false`.
2. **`--context <id-or-name>` / `--context=<id-or-name>`:**
   - Selects the initial **AI Context** at startup.
   - Matches either a canonical `id` (e.g., `workspace:platform-hub`) or a case-insensitive directory name (e.g., `Platform-Hub`) across enabled roots (breaking ambiguity by configured root priority).
   - If matched and neither `-e`/`--command` nor `-d`/`--working-directory` overrides it, opens/focuses the initial window filtered to that Context with a **Context Session** in its `cwd` (if the initial window opens before the first background scan finishes, it holds `pending_cli_context` and applies the Context filter and opens/re-targets the initial session once the initial scan completes).
3. **`--agent <profile>` / `--agent=<profile>`:**
   - Sets the initial **Agent Profile** (`agy`, `claude`, `copilot`, or `opencode`, case-insensitive) for the session without overwriting `selected_agent_profile` in `ai_contexts.json`.

**Startup Window & Invalid Value Rules:**
- **Interaction with `open_startup_tabs_window` (`src/main.rs:208–211`):** Passing `--context`, `--agent`, or `--contexts-root` ensures a workspace window opens (updating the condition `!opened_startup || cli.new_window || cli.new_tab || cli.command.is_some() || cli.cwd.is_some() || cli.context.is_some() || cli.agent.is_some() || !cli.contexts_root.is_empty()`), or passes the CLI context/agent options to `spawn_new_window` when opening a new window. When `open_startup_tabs_window` opens a startup-tabs window and `--context`/`--agent` are also passed without `--new-window`, the spawned window receives the CLI `--context` and `--agent` selection while startup custom tabs remain unaffected (`ai_context_id: None`).
- **Invalid `--agent`:** Log a warning to `stderr` and fall back to the persisted `selected_agent_profile` (never abort launch).
- **Unmatched `--context`:** Log a warning to `stderr`, keep `All Sessions` active (never silently select a wrong Context), and surface a dismissible non-blocking notice in the sidebar header.
- **Missing/unreadable `--contexts-root`:** Log a warning to `stderr` and skip that root gracefully.

### 2.3 User Config Persistence, Sidebar Sizing & `Roots` Popover
- Persisted in `config_dir()/ai_contexts.json` via `config::atomic_write_json`.
- Stores:
  - Configured `ContextRoot` list (`path`, `hub_mode`, `enabled`)
  - `show_non_hub_folders: bool` (default `false`)
  - `selected_agent_profile: AgentProfile` (default `agy`)
  - `sidebar_open: bool` (default `true`)
  - `sidebar_width: f32` (default `260.0`, persisted clamp `200.0..=340.0`)
- **Minimum Window Size Compatibility:** Because `term_window_options` (`src/app_state.rs:298`) sets `window_min_size` to `420x260px`, the layout must enforce:
  - `ViewMode::Terminal` main pane uses `.min_w_0()` so GPUI flex shrinkage never overflows or clips right-edge window controls.
  - Effective runtime sidebar width is `sidebar_width.clamp(200.0, (window_width - 200.0).max(200.0))` when `window_width >= 440.0`, and automatically collapses (or overlays) when `window_width < 440.0` so the terminal pane always keeps at least `200px` usable width.
- The `Roots` popover in the sidebar footer lets the user:
  - Add a folder path (tilde-expanded or absolute)
  - Remove a root
  - Toggle `hub_mode` per root
  - Enable/disable a root
  - Toggle `Show non-hub folders`
  - Every mutation persists atomically and triggers a non-blocking background rescan.

## 3. Hub, AI Context & Sub-Repository Discovery

### 3.1 Context Discovery Rules
For each enabled `Context Root`:
- **Mandatory Exclusions (always skipped, regardless of `hub_mode`):**
  - Exact names: `_keys`, `__TO_REVIEW`, `Deprecated`, `node_modules`, `target`
  - Any directory starting with `_` (sensitive folders)
  - Any hidden directory starting with `.` (e.g., `.agents`, `.claude`, `.github`, `.plans`, `.vscode`)
  - Non-directory entries (regular files)
- **`hub_mode: true` (e.g., `Workspace`):**
  - A non-excluded direct child directory is discovered as an **AI Context** (and marked as a **Hub**) if:
    - Its directory name ends with `-Hub` (case-sensitive suffix `-Hub`), **OR**
    - It contains at least one **Context File** (`AGENTS.md`, `CLAUDE.md`, or `CONTEXT.md`) directly inside it.
  - Expected discovery with defaults: `Cloud-Hub`, `Data-Hub`, `DevOps-Hub`, `Infra-Hub`, `Platform-Hub`, `Shared-Hub` (plus any non-`-Hub` folder that has a direct `AGENTS.md`, `CLAUDE.md`, or `CONTEXT.md`).
  - Unstructured direct child folders lacking both `-Hub` and direct Context Files (e.g., `Apps`, `Scratch`) remain hidden unless `Show non-hub folders` is enabled.
- **`hub_mode: false` (e.g., `Personal`):**
  - Every non-excluded direct child directory is discovered as an **AI Context**.
- **Error Handling:**
  - Read errors such as `std::io::ErrorKind::PermissionDenied` (and broken symlinks or unreadable directory entries) are caught per entry and skipped silently so one restricted folder never aborts scanning of siblings or other roots.

### 3.2 Canonical Identity & Ordering
- Each **AI Context** receives a deterministic `id` derived from `<root_slug>:<context_slug>` (lowercased, normalized; e.g., `workspace:platform-hub`). Collisions across distinct roots are disambiguated deterministically.
- Contexts are ordered deterministically by enabled root order, then alphabetically (case-insensitive) within each root.

### 3.3 Sub-Repository Discovery
Under each discovered **AI Context** `<context>`:
- Inspect `<context>/harness` (if it exists as a directory): listed as a **Sub-Repository** (`harness`).
- Inspect `<context>/repos` up to **depth 2**:
  - Depth 1: `<context>/repos/<repo>`
  - Depth 2: `<context>/repos/<area>/<repo>`
  - Skip `Deprecated/` (and hidden `.` / `_`-prefixed / `node_modules` / `target` directories) at every depth.
  - Depth-2 logic: if `<context>/repos/<entry>` is not itself a git repository (no `.git` entry) and contains nested non-excluded subdirectories, traverse one additional level (`repos/<area>/<repo>`); if it contains `.git` or has no non-excluded child directories, treat `repos/<entry>` itself as a **Sub-Repository**.
  - **Error Handling:** Catch `PermissionDenied` and unreadable entries per directory at every depth (`harness/`, `repos/`, and depth-2 `<area>/`) and skip silently without aborting sibling Sub-Repositories or parent Context discovery.
- Clicking a **Sub-Repository** opens a new **Context Session** (`TermTab`) with `cwd = <sub_repo_path>` and `ai_context_id = Some(<parent_context_id>)`.

## 4. Sidebar & Terminal Session Filtering

### 4.1 Sidebar Structure
- Collapsible left sidebar rendered inside `TermWindow` alongside the main terminal area (plus headerbar toggle button).
- Pinned top item: **`All Sessions`** (shows total open tabs across all contexts and clears filtering).
- Scrollable AI Context list (`overflow_y_scroll()`):
  - Displays each **AI Context** name, Hub/folder indicator, and an active **Context Session** count badge (muted or hidden when `0`).
  - Expanding or selecting a Context surfaces its **Sub-Repositories**, **Context Files**, and **Skills** panel.
- Sidebar footer: `Roots` popover trigger and `+ New Context` button.

### 4.2 Context Session Binding & Persistence Isolation
- Every `TermTab` carries `ai_context_id: Option<String>`.
- Tabs launched from an AI Context, Sub-Repository, Skill, or while an AI Context is selected store `ai_context_id = Some(context.id)`.
- **Zero `tabs.json` pollution:**
  - Context Sessions keep `custom_entry_id = None` and `restore = None`, so `TermWindow::finalize_close_tab` (`src/window.rs:329–349`) and `TermWindow::record_all_tabs` (`src/window.rs:380–394`) never persist them to `CustomTabsStore` (`tabs.json`).
  - **Customization Guard (`save_tab_customization`, `src/window.rs:479–499`):** Visual customization (`F2` / right-click Customize Tab) on a Context Session (`t.ai_context_id.is_some()`) may update the tab's transient in-memory `custom_title`/`custom_color`, **but must NOT invoke `CustomTabsStore::save_open`** or set `custom_entry_id`. In the Customize Tab popover for Context Sessions, `startup` / persistent-preset controls are hidden or disabled with an explanatory note.

### 4.3 Filtering, Tab Bar, Focus & Action Isolation
- **Selecting an AI Context:**
  - Filters both the top tab bar and the sidebar session list to tabs where `tab.ai_context_id == Some(context.id)`.
  - If that Context has `>= 1` open tabs, focuses the most recently active (or first) tab belonging to that Context.
  - If that Context has `0` open tabs, renders the **Empty-Context Panel** in the main viewport without modifying or closing tabs in other Contexts.
- **Selecting `All Sessions`:**
  - Clears the Context filter (`selected_context_id = None`).
  - Top tab bar and sidebar show all open tabs in the window, including unassociated tabs (`ai_context_id == None`).
- **Tab Bar Visibility:**
  - In `ViewMode::Terminal`, the top tab bar shows only tabs matching the active filter (`visible_tab_indices()`) and appears when `visible_tabs.len() > 1`.
- **New Tab Action (`Cmd+T` / Header `+` / `menu-new-tab` / `TermTabEvent::NewTab`):**
  - When an AI Context is actively selected (or triggered from a tab with `ai_context_id`), creates a new `Context Session` inheriting that Context's `ai_context_id` and `cwd` (or the active Context tab's current `cwd` if one is focused).
  - When `All Sessions` is active, preserves standard `TermWindow::new_tab` behavior (`ai_context_id = None`).
- **Focus & Overlay Rules:**
  - `focus_active_terminal` (`src/window.rs:294–303`) checks `visible_current_tab()` and all overlays (`menu_open`, `customize`, `close_confirm`, `roots_popover_open`, `new_context_modal`, `doc_drawer_open`).
  - When the Empty-Context Panel is active (`visible_current_tab()` is `None`), `focus_active_terminal` focuses `TermWindow.focus_handle`—**never** a hidden `TermTab` from another Context.
  - Clicking outside overlays (`TermWindow::render` `on_mouse_down`, `src/window.rs:2380–2390`) dismisses `roots_popover_open` alongside `menu_open` and `customize`.
- **Filtered Action & Event Isolation:**
  - `render_headerbar` (`src/window.rs:948–980`): Uses `visible_current_tab()`. When the Empty-Context Panel is active, displays the selected Context's name (and neutral scheme headerbar colors, no hidden tab SSH/ROOT badge or running wash).
  - `on_tab_event` (`src/window.rs:213–255`):
    - `TitleChanged` / `StateChanged`: updates window title only if `tab_id` matches `visible_current_tab()`.
    - `Bell`: triggers `trigger_bell_flash` only if `tab_id` matches `visible_current_tab()` and window is active; otherwise marks `tab.needs_attention = true` (surfaced on its Context row badge).
    - `Closed` (`ChildExited`): removes the exited tab from `self.tabs` by `tab_id` safely regardless of whether it belongs to the active Context or a background Context.
    - `NewTab`: inherits the emitting tab's `ai_context_id` and `cwd`.
  - `PrevTab`, `NextTab`, `SwitchTab1..10`, `LastActiveTab`, `MoveTabLeft`, `MoveTabRight`: cycle, jump, and reorder strictly within the currently visible filtered tab indices.
  - `CloseTab` (`Cmd+W`), `CustomizeTab` (`F2`), `CopyAction`, `PasteAction`, `SelectAllAction`, `FindAction`: operate on `visible_current_tab()`, and are clean no-ops when the Empty-Context Panel is displayed (except `Copy`/`Paste` inside an open modal/editor which route to that focused control). Hidden tabs in other Contexts are never closed or mutated by keyboard shortcuts.

### 4.4 Empty-Context Panel & Window Lifecycle
- Selecting an AI Context with `0` open tabs **must keep `TermWindow` open** and render the Empty-Context workspace panel displaying:
  - Context title, path, and `Open in Finder` button
  - **Context File** status chips (`AGENTS.md`, `CLAUDE.md`, `CONTEXT.md`)
  - **Sub-Repository** quick-launch items
  - `+ New Terminal` button (spawns an interactive shell in the Context's `cwd` with `ai_context_id`)
  - `Launch Agent` button (launches the selected **Agent Profile** in the Context's `cwd`)
- **Closing the last tab of a filtered Context:**
  - If other tabs exist in `TermWindow.tabs` (belonging to other Contexts or unassociated), `TermWindow` **remains open**, keeps the Context selected, and transitions to its Empty-Context Panel.
  - Only when `TermWindow.tabs.is_empty()` (zero tabs remaining across the entire window) does `TermWindow` set `force_close = true` and call `window.remove_window()`.

## 5. Folder, Context Creation & Inline Documentation

### 5.1 `+ New Context` Modal
Triggered from the sidebar footer:
1. **Parent Root selector:** Dropdown/segmented selector listing configured `Context Roots` (`Workspace`, `Personal`, or custom root).
2. **Name input (single-line `TextInput`, reading `.read(cx).text.clone()`):**
   - Validated continuously on change and on submit against:
     - Regex: `^[A-Za-z0-9][A-Za-z0-9._-]{1,63}$` (length 2–64, starts with ASCII alphanumeric).
     - Reject `/`, `\`, `..`, leading `_` or `.`.
     - Reject reserved names: `_keys`, `__TO_REVIEW`, `Deprecated` (case-insensitive check).
     - Reject duplicates against existing directories in the chosen root (case-insensitive check).
   - When the selected root has `hub_mode: true` and the entered name does not end with `-Hub`, show a non-blocking hint (`Tip: Multi-repo hubs typically end with -Hub`) with an optional one-click suffix helper.
3. **Bootstrap checkboxes:**
   - `Initialize Git repository (git init)`
   - `Create AGENTS.md` (Workspace pointer template)
   - `Create CONTEXT.md` (canonical glossary template)
4. **Creation:** Creates the directory, runs selected bootstrap steps asynchronously via `cx.background_executor()`, triggers a catalog rescan, and selects the new AI Context.

### 5.2 `Open in Finder`
- Available on every AI Context row / header / Empty-Context Panel.
- Opens `<context_path>` in the OS file manager (`open::that(&context_path)` / `open "<context_path>"` on macOS).

### 5.3 Inline Context Files (`AGENTS.md`, `CLAUDE.md`, `CONTEXT.md`)
- Chips indicate **Present** (solid/accented) vs. **Missing** (muted/dashed) status for each of the three canonical **Context Files**.
- **Multi-line Markdown Editor Requirement:** Because existing `TextInput` (`src/text_input.rs:255, 272–278, 393, 414`) is strictly single-line (`30px` height, strips `\r`/`\n` on paste, submits on `Enter`), the inline drawer uses a dedicated **multi-line Markdown editor** (`MarkdownEditor`) supporting:
  - Multi-line text rendering and vertical scrolling (`overflow_y_scroll()`),
  - `Enter` inserting newlines and `Cmd+V` preserving multi-line clipboard content,
  - `Preview` (rendered/formatted Markdown summary) and `Edit` mode toggle,
  - `Save` (atomic write) and `Cancel` (discard unsaved changes, `Esc` closes drawer when clean or prompts/reverts).
- **Clicking a Present chip:** Opens the inline Markdown drawer with file contents loaded.
- **Clicking a Missing chip:** Scaffolds the file immediately and opens it in the inline drawer:
  - `CLAUDE.md`: defaults to `@AGENTS.md\n` (matching workspace convention).
  - `AGENTS.md`: defaults to a clean agent-instructions starter template referencing `CONTEXT.md`.
  - `CONTEXT.md`: defaults to a pure domain-glossary starter template (`# <Context Name>\n\n## Language\n`).

## 6. Skills Discovery & Launching ("No Gatilho" vs "Immediate")

### 6.1 `SKILL.md` Frontmatter Parsing
- Parses YAML frontmatter bounded by leading `---` and closing `---`.
- Extracts:
  - `name`: trimmed string value; falls back to the skill directory name if `name` is missing or empty.
  - `description`: trimmed string value (supporting single-line quoted/unquoted values and simple multi-line/folded scalar blocks); defaults to empty string if absent.
- Unreadable or malformed `SKILL.md` files are skipped gracefully (or treated as directory-name fallback if frontmatter is absent).

### 6.2 Priority Scopes & Deduplication
For a given **AI Context** `<context>` under **Context Root** `<root>` (with injectable global skill roots defaulting to `~/.agents/skills` and `~/.claude/skills`), Skills are discovered across three scopes in strict precedence order:
1. **`Hub`** (highest priority):
   - `<context>/.agents/skills/*/SKILL.md`
   - `<context>/.claude/skills/*/SKILL.md`
   - `<context>/skills/*/SKILL.md`
   - `<context>/harness/.claude/skills/*/SKILL.md`
2. **`Shared-Hub`**:
   - `<root>/Shared-Hub/skills/*/SKILL.md`
   - `<root>/Shared-Hub/skills/<pack>/skills/*/SKILL.md`
   - `<root>/.agents/skills/*/SKILL.md`
   - `<root>/.claude/skills/*/SKILL.md`
3. **`Global`** (lowest priority):
   - `<global_agents_skills>/*/SKILL.md` (default `~/.agents/skills/*/SKILL.md`)
   - `<global_claude_skills>/*/SKILL.md` (default `~/.claude/skills/*/SKILL.md`)

- **Deduplication:** Deduplicated by `Skill.name`. When multiple scopes define the same `name`, the higher-priority scope (`Hub` > `Shared-Hub` > `Global`) wins. Within the same tier, earlier path patterns win, then alphabetical directory order.

### 6.3 Agent Profile Selector, `Skill Launcher` (`Cmd+Shift+S` / `F6`) & Launch Spec Formatting
- Segmented toggle in the Skills panel & `Skill Launcher` modal: **`agy`** | **`claude`** | **`copilot`** (plus `opencode` supported via CLI/config).
- **Dedicated Skill Launcher Shortcut (`OpenSkillLauncher`):**
  - Bound to `Cmd+Shift+S` and `F6` on macOS (`Ctrl+Shift+S` and `F6` on Linux/Windows), plus a headerbar/sidebar `⚡ Skills` trigger and `Shell` menu item.
  - Opens a keyboard-first overlay showing the **`agy` | `claude` | `copilot`** AI selector (`Tab` cycles `agy -> claude -> copilot`), auto-focused skill search input, and filtered Skills (`Hub` > `Shared-Hub` > `Global`) navigable with `Up`/`Down`.
  - `Enter` (or row click) launches in **`No Gatilho`** mode (`submit_command = false`); `Shift+Enter` (or `▶` button) launches in **`Immediate`** mode (`submit_command = true`); `Escape` dismisses and restores focus.
- Exact **Launch Spec** command strings (shell-escaped as needed for `<name>` and `<SKILL.md_path>`):
  - **`agy`**: `agy -i "Use the skill <name> (<SKILL.md_path>): "` (`No Gatilho`) / `agy -i "Use the skill <name> (<SKILL.md_path>)"` (`Immediate`)
  - **`claude`**: `claude "Use the skill <name> (<SKILL.md_path>): "` (`No Gatilho`) / `claude "Use the skill <name> (<SKILL.md_path>)"` (`Immediate`)
  - **`copilot`**: `copilot -i "Use the skill <name> (<SKILL.md_path>): "` (`No Gatilho`) / `copilot -i "Use the skill <name> (<SKILL.md_path>)"` (`Immediate`)
  - **`opencode`**: `opencode --prompt "Use the skill <name> (<SKILL.md_path>): "` (`No Gatilho`) / `opencode --prompt "Use the skill <name> (<SKILL.md_path>)"` (`Immediate`)
- Target working directory (`cwd`): the selected **Sub-Repository** `cwd` if launched from a Sub-Repository context, otherwise `<context_path>`.
- **Interactive Login Shell Execution Guarantee:** Commands are always injected into an interactive login shell PTY (`TerminalBackend::spawn` with `command = None`, e.g., `zsh -l` on macOS) rather than spawned directly with `command = Some(...)`, ensuring shell functions and aliases defined in `~/.zshrc` / `~/.zprofile` (such as `agy()`) resolve correctly.

### 6.4 Trigger Modes (`No Gatilho` vs `Immediate`) & Timing Safety
- **Active-Tab Reuse Eligibility (Dirty-Prompt & Lag Protection):**
  An existing tab in the selected Context may only be reused for a Skill launch if **all** of the following hold:
  1. It is the currently focused visible tab of that Context (`tab.ai_context_id == Some(ctx_id)`),
  2. `!tab.shell_exited` and `!tab.closing`,
  3. `tab.pending_command.is_none()` (never append onto an already-staged `No Gatilho` or startup command),
  4. `tab.prompt_looks_empty()` (`src/terminal_view.rs:987–1000`, ensuring the user has not typed partial input at the prompt),
  5. Live `classify_pty(tab.backend.pty_fd, tab.backend.shell_pid).kind == SessionKind::Idle` (checked synchronously at launch time rather than relying on the 500 ms `poll_process_state` cache at `src/terminal_view.rs:297`), and
  6. The tab's current `cwd` matches the target `cwd` (when launching into a specific Sub-Repository, a tab sitting in another directory spawns a fresh tab in the Sub-Repository's `cwd`).
  If any condition fails, **spawn a new `Context Session`** (`TermTab`) in the target `cwd`.
- **Main Skill row click (`Trigger Mode::NoGatilho`, `submit_command = false`):**
  - If an eligible idle tab is reused: writes `<command>` bytes directly to its PTY **without `\r`** and focuses that terminal.
  - Otherwise: spawns a new `Context Session` (`TermTab`) with `ai_context_id = Some(ctx_id)`, `pending_command = Some(command)`, and `pending_command_submit = false`.
- **`▶` button (`Trigger Mode::Immediate`, `submit_command = true`):**
  - Same reuse/spawn decision, writing `<command>\r` (with carriage return) to execute immediately.
- **Debounced Startup Injection & Cancellation (`src/terminal_view.rs`):**
  - When a fresh `TermTab` is spawned with `pending_command`, `handle_backend_events` debounces `BackendEvent::Wakeup` using a resettable `PROMPT_SETTLE_MS` (150 ms) quiet window (instead of firing blindly 150 ms after the very first byte of MOTD/prompt output) capped by `FIRST_PROMPT_WAIT_MS` (2000 ms), and verifies `classify_pty` is `Idle` before injecting so `.zshrc` functions (`agy()`) and ZLE are ready.
  - If the user types into the tab (`TermTab::on_key_down`) before `flush_pending_command` fires, `pending_command` is cleared (`None`) so typed input is never corrupted.

## 7. Acceptance Criteria

- **AC-1 (Default & Hub Discovery):** Launching with default config discovers Workspace Hubs (`Cloud-Hub`, `Data-Hub`, `DevOps-Hub`, `Infra-Hub`, `Platform-Hub`, `Shared-Hub`) AND any non-`-Hub`-suffixed directory under `hub_mode: true` that contains a direct **Context File** (`AGENTS.md`, `CLAUDE.md`, or `CONTEXT.md`), while hiding `_keys`, `__TO_REVIEW`, `Deprecated`, `.agents`, `.claude`, `.github`, `.plans`, `.vscode`, `node_modules`, `target`, and unstructured non-hub folders (`Apps`, `Scratch`) until `Show non-hub folders` is toggled.
- **AC-2 (Personal & Permission Resilience):** Enabling `~/Projects/Personal` (`hub_mode: false`) lists all non-hidden, non-`_`-prefixed folders regardless of Context Files; `PermissionDenied` on any entry skips only that entry without aborting the scan.
- **AC-3 (CLI Root, Context & Agent Flags):**
  - Passing `--contexts-root /tmp/my-hubs` adds that root for the session without modifying `ai_contexts.json`, and auto-enables `hub_mode` if any direct child matches `*-Hub`.
  - Passing `--context Platform-Hub` (or `workspace:platform-hub`) opens a window with `Platform-Hub` selected and a `Context Session` in its `cwd`, interacting cleanly with `open_startup_tabs_window` (`src/main.rs:208–211`). An unmatched `--context` warns to `stderr` and leaves `All Sessions` active without crashing.
  - Passing `--agent claude` (or `copilot` / `agy` / `opencode`) selects that profile for the session without mutating persisted `ai_contexts.json`; an invalid `--agent` warns to `stderr` and falls back to the persisted default.
- **AC-4 (Sub-Repositories & Permission Tolerance):** Expanding a Hub lists `harness/` and `repos/` up to depth 2 while skipping `Deprecated/` and tolerating `PermissionDenied` per entry. Clicking a Sub-Repository opens a `TermTab` in that sub-repo's `cwd` tagged with the parent Context's `ai_context_id`.
- **AC-5 (Filtering, Focus & Action Isolation):** Clicking an AI Context filters both the tab bar and sidebar session list to tabs with matching `ai_context_id` and updates badge counts. `PrevTab`, `NextTab`, `SwitchTab1..10`, `MoveTabLeft`, `MoveTabRight`, `LastActiveTab`, `render_headerbar`, `Copy`/`Paste`/`SelectAll`/`Find`, and `CloseTab` operate strictly on the visible filtered tabs. Clicking `All Sessions` restores all open tabs.
- **AC-6 (Empty-Context, Layout Min-Width & Window Lifecycle):** Selecting a Context with `0` tabs keeps `TermWindow` open, displays the Empty-Context Panel, and focuses `TermWindow.focus_handle` (never a hidden tab). Closing the last tab of a filtered Context while tabs remain open in other Contexts keeps `TermWindow` open and transitions to the Empty-Context Panel; closing the last tab across all Contexts closes the window. At `420x260px` minimum window size, `ViewMode::Terminal` shrinks cleanly (`.min_w_0()`) without clipping controls.
- **AC-7 (`tabs.json` Non-Pollution):** Opening, customizing (`F2`/right-click via `save_tab_customization`), and closing Context Sessions (including Skill launches) never adds or updates entries in `CustomTabsStore` (`tabs.json`).
- **AC-8 (`+ New Context` Validation & Bootstrap):** Invalid names (`/`, `\`, `..`, leading `_` or `.`, duplicates, `_keys`, `__TO_REVIEW`, `Deprecated`, length < 2 or > 64) disable submission with an inline validation message. Valid creation bootstraps selected `git init`, `AGENTS.md`, and `CONTEXT.md`, rescans, and selects the new Context.
- **AC-9 (Multi-line Inline Context Files):** Clicking a missing `CLAUDE.md` chip creates `@AGENTS.md` and opens the multi-line Markdown drawer; clicking a present chip opens the multi-line Markdown viewer/editor (supporting `Enter` newlines and multi-line paste) and saves edits atomically.
- **AC-10 (Skills Deduplication, Shell Resolution & Safe Launch Modes):**
  - Skills present in both `Hub` and `Shared-Hub` or `Global` appear once under `Hub` precedence (with injectable global skill roots for deterministic tests).
  - Launching a Skill spawns a new interactive login shell (`zsh -l` on macOS, `command: None`) so `.zshrc` functions like `agy()` resolve, targeting the Context or selected Sub-Repository `cwd`.
  - Clicking a Skill row (`No Gatilho`) pre-fills the exact `agy`/`claude`/`copilot`/`opencode` command without `\r`; clicking `▶` (`Immediate`) appends `\r` and executes immediately.
  - Pressing `Cmd+Shift+S` / `F6` opens the keyboard-first `Skill Launcher` modal where `Tab` cycles `agy` -> `claude` -> `copilot`, `Up`/`Down` selects a Skill, `Enter` stages `No Gatilho`, and `Shift+Enter` runs `Immediate`.
  - Dirty-prompt protection: if the active tab has `!prompt_looks_empty()`, `pending_command.is_some()`, a live non-idle foreground process, or a different `cwd`, Velocitty spawns a new `Context Session` instead of injecting into the dirty/busy tab; typing before `flush_pending_command` clears `pending_command` on `on_key_down`.
- **AC-11 (Non-Blocking Scans):** Filesystem discovery runs on `cx.background_executor()` and never stalls terminal rendering or keyboard input on the GPUI foreground thread.
