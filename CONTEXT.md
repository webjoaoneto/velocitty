# Velocitty AI Context Manager

Manages AI-oriented workspace discovery, isolated terminal sessions, context documentation, and skill-driven agent launching inside Velocitty.

## Language

### Workspace Topology

**Context Root**:
A configured top-level directory whose direct child folders are scanned to discover AI Contexts.
_Avoid_: Workspace root, base folder, project directory

**AI Context**:
A discovered workspace directory representing a distinct domain or project scope that owns its sessions, Context Files, Sub-Repositories, and local Skills.
_Avoid_: Project, workspace, folder, tab group

**Hub**:
An AI Context organized around multi-repository coordination, identified by a `-Hub` naming convention or the presence of canonical Context Files under a Hub-enabled Context Root.
_Avoid_: Monorepo, umbrella repo, superproject

**Sub-Repository**:
A nested codebase directory inside an AI Context's harness or repositories tree that opens sessions in its own working directory while belonging to the parent AI Context.
_Avoid_: Submodule, child project, nested repo

**Folder Context**:
An AI Context that is exactly one directory added on its own, opened as is, without scanning its children or detecting a Hub.
_Avoid_: Folder root, bookmark, shortcut

**Context Group**:
A user-named, collapsible sidebar section that organizes AI Contexts across Context Roots without moving anything on disk.
_Avoid_: Category, workspace, tab group, folder

### Sessions & Documentation

**Context Session**:
A transient interactive terminal tab bound to an AI Context by identity, omitted from saved custom-tab presets even if visually customized.
_Avoid_: Custom tab, saved tab, terminal instance, shell tab

**Context File**:
A Markdown instruction or domain-knowledge document owned by an AI Context (`AGENTS.md`, `CLAUDE.md`, or `CONTEXT.md`) that conveys workspace conventions, agent directives, or canonical vocabulary.
_Avoid_: Config file, readme, prompt file, doc chip

### Skills & Launching

**Agent Profile**:
A selectable AI CLI target (`agy`, `claude`, `copilot`, or secondary `opencode`) that defines the invocation syntax for launching a Skill.
_Avoid_: CLI tool, provider, runner, backend

**Skill**:
A reusable capability package discovered by precedence scope (`Hub`, `Shared-Hub`, or `Global`) whose metadata defines a canonical name and description.
_Avoid_: Plugin, macro, command, workflow

**Launch Spec**:
A resolved invocation pairing an Agent Profile, a Skill, a target working directory, and a Trigger Mode for execution inside a Context Session.
_Avoid_: Command string, launch config, shell payload

**Trigger Mode**:
The execution policy determining whether a Launch Spec is staged in the prompt awaiting user arguments (`No Gatilho`) or submitted immediately (`Immediate`).
_Avoid_: Submit flag, auto-run, execution mode

**No Gatilho**:
The Trigger Mode that pre-fills a Launch Spec in the active Context Session prompt without submitting it, letting the operator inspect or append arguments first.
_Avoid_: Dry run, draft mode, stage-only

**Immediate**:
The Trigger Mode that submits a Launch Spec immediately upon injection into the Context Session.
_Avoid_: Auto-submit, run now, force-run
