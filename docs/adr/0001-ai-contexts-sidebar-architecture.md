# ADR-0001: AI Contexts Sidebar & Session Architecture

Status: accepted

## Context

Velocitty needs an AI Context Manager sidebar supporting multi-root directory discovery (`Workspace` Hubs, `Personal` projects, `--contexts-root`, `--context`, and `--agent` CLI flags), `Sub-Repository` quick-launch, per-Context `TermTab` filtering, multi-line `Context File` editing, and `Skill` launching into `agy`, `claude`, `copilot`, and `opencode` (including a keyboard-first `Skill Launcher` via `Cmd+Shift+S` / `F6`).

Six architectural constraints discovered in the existing codebase shape this design:
1. **UI framework isolation & testability:** Velocitty uses `gpui 0.3.0`, which cannot be instantiated lightly in unit tests. Putting filesystem traversal, YAML frontmatter parsing, validation, and command formatting inside GPUI views would make core logic untestable and scatter rules across UI handlers. Additionally, scanning `~/.agents` / `~/.claude` unconditionally would couple unit tests to the host user's home directory.
2. **Existing `TermTab` startup, prompt readiness & `CustomTabsStore` persistence:**
   - `TerminalBackend::spawn` (`src/terminal_backend.rs:430–458`) only starts an interactive login shell (`zsh -l` on macOS) when `command` is `None`.
   - `TermTab::handle_backend_events` (`src/terminal_view.rs:384–396`) currently schedules a one-shot `PROMPT_SETTLE_MS` (150 ms) timer on the *first* `Wakeup` without debouncing subsequent output, risking injection before `.zshrc` functions (like `agy()`) or ZLE finish loading; and `TermTab::new` (`src/terminal_view.rs:140–174, 317–327`) hardcodes `pending_command` from `restore.run` / `startup_command`.
   - `TermWindow::finalize_close_tab` (`src/window.rs:329–349`), `TermWindow::record_all_tabs` (`src/window.rs:380–394`), and `TermWindow::save_tab_customization` (`src/window.rs:479–499`) persist any tab with `custom_entry_id = Some(id)` or customized title/color/run fields into `state_dir()/tabs.json`.
   - Relying solely on `SessionKind::Idle` from `poll_process_state` (`src/terminal_view.rs:297`, 500 ms interval) can race with recently launched commands or already-staged `No Gatilho` text unless `prompt_looks_empty()` (`src/terminal_view.rs:987–1000`), `pending_command.is_none()`, and live `classify_pty` are checked.
3. **Interactive responsiveness:** Scanning large project trees (including `repos/` depth 2 and multi-tier `SKILL.md` scopes) synchronously on the GPUI main thread would block PTY redraws and keystrokes.
4. **Window lifecycle, focus, layout & action isolation under filtering:**
   - `TermWindow::finalize_close_tab` (`src/window.rs:357–361`) closes the window whenever `self.tabs.is_empty()`.
   - `term_window_options` (`src/app_state.rs:298`) sets `window_min_size` to `420x260px`, while `ViewMode::Terminal` (`src/window.rs:2394–2399`) lacks `.min_w_0()`.
   - `focus_active_terminal` (`src/window.rs:294–303`), `render_headerbar` (`src/window.rs:948–980`), `on_tab_event` (`src/window.rs:213–255`), `LastActiveTab` (`src/window.rs:2353`), `MoveTabLeft`/`MoveTabRight` (`src/window.rs:2360–2369`), `CustomizeTab` (`src/window.rs:2286`), `menu-new-tab` (`src/window.rs:1455`), and `Copy`/`Paste`/`SelectAll`/`Find` (`src/window.rs:2314–2333`) all assume `self.current_tab()` / `self.active_index` is always valid and visible.
5. **Single-line `TextInput` limitation:** `src/text_input.rs` strips `\r`/`\n` on paste (line 255), triggers `on_submit` on `Enter` (lines 272–278), and shapes a fixed `30px` single line (lines 393, 414), so it cannot edit multi-line Markdown `Context Files`.
6. **CLI startup routing (`src/main.rs:208–211`):** `open_startup_tabs_window` can return `true` and skip `spawn_new_window` unless `--contexts-root`, `--context`, and `--agent` flags are wired into startup dispatch.

## Decision

### 1. Deep Headless Module `src/ai_contexts.rs` (4 Seams, Zero GPUI) + Thin UI `src/ai_contexts_view.rs`

All domain logic and filesystem I/O live in a headless module `src/ai_contexts.rs` with **zero `gpui` dependency**, giving callers high **leverage** and maintainers **locality**. Rather than splitting into shallow pass-through modules, `src/ai_contexts.rs` hides discovery, exclusions, deduplication, validation, and command escaping behind a compact **interface** organized around **four seams**:

1. **Configuration, CLI & Root Resolution Seam (`ContextConfig`, `CliContextOverrides`, `resolve_effective_roots`, `resolve_cli_context`, `parse_agent_profile`)**:
   - Loads/saves `config_dir()/ai_contexts.json` via `crate::config::atomic_write_json`.
   - Merges persisted roots with CLI `--contexts-root` flags (auto-detecting `hub_mode` when a direct child matches `*-Hub`), parses `--agent` (`agy` | `claude` | `opencode`), and resolves `--context` against discovered Contexts without mutating persisted config.
2. **Workspace Discovery Seam (`discover_catalog`)**:
   - Traverses enabled `Context Root` directories on demand, enforcing `hub_mode` markers (`*-Hub` or direct `AGENTS.md`/`CLAUDE.md`/`CONTEXT.md`), mandatory exclusions (`_keys`, `__TO_REVIEW`, `Deprecated`, `.*`, `_*`, `node_modules`, `target`), `Show non-hub folders`, `Sub-Repository` traversal (`harness/` and `repos/` depth <= 2), `Context File` presence detection, and per-entry `PermissionDenied` tolerance across both root and sub-repository scans.
   - Returns an immutable `ContextCatalog` snapshot so callers receive values without side effects.
3. **Skills & Launch Spec Seam (`discover_skills_for_context`, `build_launch_spec`)**:
   - Accepts explicit `global_skill_roots: &[PathBuf]` (defaulting in production to `[home_dir().join(".agents/skills"), home_dir().join(".claude/skills")]`) so unit tests pass isolated temporary directories and never touch the host user's `~`.
   - Scans `Hub` > `Shared-Hub` > `Global` skill paths, parses `SKILL.md` YAML frontmatter (`name` with directory fallback, `description`), deduplicates by `name` preserving tier priority, and constructs shell-quoted `LaunchSpec` strings for `AgentProfile` (`agy`, `claude`, `opencode`) and `TriggerMode` (`NoGatilho` vs `Immediate`).
4. **Context Lifecycle & Document Seam (`validate_context_name`, `create_context`, `read_context_file`, `scaffold_or_write_context_file`)**:
   - Validates new Context names (`^[A-Za-z0-9][A-Za-z0-9._-]{1,63}$`, reserved/duplicate rejections), creates directories, runs optional `git init` and template scaffolding (`AGENTS.md`, `CLAUDE.md` -> `@AGENTS.md`, `CONTEXT.md`), and performs atomic document reads/writes.

All four seams depend only on `std` / `serde` / `crate::config` (local-substitutable filesystem tested directly against temporary directories—no mock traits needed unless a second non-FS adapter is introduced).

`src/ai_contexts_view.rs` is a thin GPUI adapter owning UI presentation state (sidebar open/width clamped against `window_min_size` `420x260px` so `ViewMode::Terminal` keeps `.min_w_0()` and `>= 200px` width, expanded Contexts, `Roots` popover, `+ New Context` modal, and `overflow_y_scroll()` lists).
- Single-line inputs (`+ New Context` name, `Roots` path) reuse `TextInput` (`src/text_input.rs`, reading `.read(cx).text.clone()`).
- Inline multi-line editing of `AGENTS.md`, `CLAUDE.md`, and `CONTEXT.md` uses a dedicated **multi-line `MarkdownEditor`** entity (supporting `Enter` newlines, multi-line paste, scrolling, and `Preview`/`Edit` toggle) instead of `TextInput`.

**CLI Startup Wiring (`src/main.rs:29–104, 208–211`):**
- Extend `CliOptions` with `contexts_roots: Vec<PathBuf>`, `context: Option<String>`, and `agent: Option<String>`.
- Update `src/main.rs:209` so CLI context flags (`!cli.contexts_roots.is_empty() || cli.context.is_some() || cli.agent.is_some()`) open a workspace window when needed via `spawn_new_window` (passing CLI context/agent overrides to `TermWindow`), and log non-fatal warnings to `stderr` for invalid `--agent`, unmatched `--context`, or unreadable `--contexts-root`.

### 2. `TermTab.ai_context_id` + `pending_command_submit: bool` (Debounced Shell Injection, Dirty-Prompt Guard, No `tabs.json` Pollution)

Extend `TermTab` (`src/terminal_view.rs`) and `TermWindow::new_tab` (`src/window.rs:163–211`):
- Add `pub ai_context_id: Option<String>` and `pub pending_command_submit: bool` (defaulting to `true` for existing `restore.run` / `startup_command` callers).
- Extend `TermTab::new` (`src/terminal_view.rs:140–174`) and `TermWindow::new_tab` to accept `ai_context_id: Option<String>`, `pending_command: Option<String>`, and `pending_command_submit: bool`, so `TermTab::start_background_tasks` (`src/terminal_view.rs:317–327`) automatically schedules the `FIRST_PROMPT_WAIT_MS` (2000 ms) fallback timer for Skill launches as well.
- In `TermTab::flush_pending_command` (`src/terminal_view.rs:330–338`), write `format!("{cmd}\r")` when `pending_command_submit` is `true` (**Immediate**) or `cmd.as_bytes()` without `\r` when `false` (**No Gatilho**).

**Debounced `Wakeup` Settling (Fixing the 150 ms First-Wakeup Race):**
- In `TermTab::handle_backend_events` (`src/terminal_view.rs:384–396`), replace the single-shot `pending_prompt_scheduled` flag with a monotonic `pending_wakeup_gen: u64`. Each `BackendEvent::Wakeup` while `self.pending_command.is_some()` increments `pending_wakeup_gen` and schedules a `PROMPT_SETTLE_MS` (150 ms) timer; the timer only flushes if `gen == self.pending_wakeup_gen` **and** live `classify_pty(self.backend.pty_fd, self.backend.shell_pid).kind == SessionKind::Idle`.
- The `FIRST_PROMPT_WAIT_MS` (2000 ms) fallback remains as an upper bound for quiet prompts, and `TermTab::on_key_down` (`src/terminal_view.rs:764`) still clears `self.pending_command = None` if the user types first.

**Why interactive login shell + `pending_command` instead of `TerminalBackend::spawn(..., Some(cmd), ...)`:**
- `TerminalBackend::spawn` with `command = None` spawns `zsh -l` (or user's login shell), sourcing `.zprofile` and `.zshrc` so shell functions and aliases such as `agy()` resolve identically to manual typing, and leaving the shell interactive after the agent exits.

**Dirty-Prompt & Lag-Safe Active-Tab Reuse:**
- When launching a Skill for Context `ctx_id` into `target_cwd`, `TermWindow` reuses `visible_current_tab()` **only if all hold**:
  1. `tab.ai_context_id.as_deref() == Some(ctx_id)`
  2. `!tab.shell_exited && !tab.closing`
  3. `tab.pending_command.is_none()` (never clobber or append to an existing staged command)
  4. `tab.prompt_looks_empty()` (`src/terminal_view.rs:987–1000`)
  5. Live `classify_pty(tab.backend.pty_fd, tab.backend.shell_pid).kind == SessionKind::Idle` (eliminates the 500 ms `poll_process_state` lag at `src/terminal_view.rs:297`)
  6. `tab.current_directory() == target_cwd` (important for Sub-Repository launches)
- Otherwise, `TermWindow` spawns a fresh `Context Session` (`TermTab`) in `target_cwd` with `ai_context_id`, `pending_command`, and `pending_command_submit`.

**`tabs.json` Non-Pollution Guard (`save_tab_customization`, `src/window.rs:479–499`):**
- Keep `custom_entry_id = None` and `restore = None` on all Context Sessions.
- Guard `TermWindow::save_tab_customization`: if `t.ai_context_id.is_some()`, return early without calling `CustomTabsStore::save_open` or setting `t.custom_entry_id`, ensuring `F2` / right-click tab customization of a Context Session never pollutes `tabs.json`.

### 3. Non-Blocking Background Scanning via `cx.background_executor()`

Root and Skill discovery runs asynchronously using the `gpui 0.3.0` executor pattern established in `src/terminal_view.rs` and `src/window.rs`:
- `TermWindow` increments a monotonic `scan_generation: u64`, spawns via `cx.spawn(async move |weak, cx| { ... })`, and executes `ai_contexts::discover_catalog(&roots, show_non_hub)` inside `cx.background_executor().spawn(async move { ... }).await`.
- On resolution, `weak.update(cx, |this, cx| ...)` verifies `generation == this.scan_generation` before swapping the `ContextCatalog` snapshot, applying any pending `--context` startup selection, and calling `cx.notify()`.
- Skill discovery for the active Context follows the same generation-guarded `background_executor` pattern.

### 4. Window Lifecycle, Focus & Filtered-Tab Isolation in `src/window.rs`

`TermWindow.tabs: Vec<Entity<TermTab>>` remains the single source of truth; Context filtering is a projection (`selected_context_id: Option<String>`), not separate per-Context tab vectors.

Define two core projection helpers on `TermWindow`:
- `visible_tab_indices(&self, cx: &App) -> Vec<usize>`: indices in `self.tabs` matching `selected_context_id` (or all indices when `None`).
- `visible_current_tab(&self, cx: &App) -> Option<&Entity<TermTab>>`: returns `self.tabs.get(self.active_index)` **only if** `selected_context_id` is `None` or matches that tab's `ai_context_id`; returns `None` when the Empty-Context Panel is active.

Required invariants across `src/window.rs`:
1. **`finalize_close_tab` (`src/window.rs:329–369`):**
   - Only close the window (`self.force_close = true; window.remove_window()`) when `self.tabs.is_empty()` **globally**.
   - If `self.tabs` is non-empty and `selected_context_id` is `Some(ctx_id)`: select the nearest remaining visible tab in `ctx_id` if any exist; if zero tabs remain in `ctx_id`, keep `selected_context_id = Some(ctx_id)`, update `window_title` to the Context name, clear terminal focus to `TermWindow.focus_handle`, and render the Empty-Context Panel without switching to another Context's tab.
2. **`focus_active_terminal` (`src/window.rs:294–303`) & Overlay Dismissal (`src/window.rs:2380–2390`):**
   - Skip terminal focusing whenever `roots_popover_open`, `new_context_modal.is_some()`, or `doc_drawer.is_some()` (alongside `menu_open`, `customize`, `close_confirm`).
   - When `visible_current_tab()` is `Some(tab)`, focus `tab.focus_handle`; when `None` (Empty-Context Panel), focus `self.focus_handle`—never a hidden tab from another Context.
   - Root `on_mouse_down` dismisses `roots_popover_open` alongside `menu_open` and `customize`.
3. **Headerbar, Events & Actions (`src/window.rs`):**
   - `render_headerbar` (`L948–980`): reads `visible_current_tab()`; shows `<Context Name>` and neutral headerbar colors when `None`.
   - `on_tab_event` (`L213–255`): `TitleChanged`/`StateChanged` check `visible_current_tab()`; `Bell` flashes only for `visible_current_tab()` (hidden tab bells set `needs_attention = true`); `Closed` (`ChildExited`) removes the closed tab by `tab_id` safely even in background Contexts; `TermTabEvent::NewTab` inherits the emitting tab's `ai_context_id` and `cwd`.
   - `LastActiveTab` (`L2353`), `PrevTab`/`NextTab`/`SwitchTab1..10`, `MoveTabLeft`/`MoveTabRight` (`L2360–2369`): operate strictly over `visible_tab_indices()`.
   - `CloseTab`, `CustomizeTab` (`L2286`), `CopyAction`, `PasteAction`, `SelectAllAction`, `FindAction` (`L2314–2333`): operate on `visible_current_tab()` and become no-ops on the Empty-Context Panel (never mutating or closing hidden tabs); `menu-new-tab` (`L1455`) inherits `selected_context_id` and its `cwd`.

## Considered Options

- **Option A (Rejected): Reuse `TextInput` (`src/text_input.rs`) for inline Markdown editing.** Rejected because `TextInput` is hardcoded to `30px` single-line `shape_line`, strips `\r`/`\n` on paste, and treats `Enter` as submit; mutating it risks regressing search, preferences, and customization inputs.
- **Option B (Rejected): Spawn agent CLIs via `TerminalBackend::spawn(..., Some(cmd), ...)` or `zsh -lic`.** Rejected because `Some(cmd)` skips `.zshrc` shell functions like `agy()` and closes the tab on exit; `zsh -lic "<cmd>"` exits when the CLI finishes and cannot support `No Gatilho` pre-fill without `\r`.
- **Option C (Rejected): Separate `HashMap<ContextId, Vec<Entity<TermTab>>>` in `TermWindow`.** Rejected because `TermWindow` lifecycle (`record_all_tabs`, `hangup_all_tabs`, `QuitApp`, `Overview`) assumes a unified `self.tabs` list; projection over `TermTab.ai_context_id` via `visible_current_tab()` preserves global invariants.

## Consequences

- **Testability:** `src/ai_contexts.rs` (including Skill precedence and CLI parsing) runs deterministically under `cargo test` with temp directories and injected `global_skill_roots`, requiring zero GPUI window, PTY, or host `~` state.
- **Minimal blast radius:** Existing `CustomTabsStore`, `Overview`, and non-Context terminal workflows keep identical behavior whenever `ai_context_id` is `None` and `pending_command_submit` defaults to `true`.
- **Invariant discipline:** All new `TermWindow` features must read `visible_current_tab()` / `visible_tab_indices()` rather than indexing `self.tabs[self.active_index]` directly.
