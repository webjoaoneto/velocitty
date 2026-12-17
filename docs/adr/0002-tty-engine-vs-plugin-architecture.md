# ADR 0002: Manter stack própria Rust/GPUI (`alacritty_terminal` + `portable-pty`) vs migrar para plugin

- **Status:** Aceito
- **Data:** 2026-12-16
- **Contexto relacionado:** [ADR 0001](0001-ai-contexts-sidebar-architecture.md), [Spec do Gerenciador de Contextos](../spec/ai-context-manager.md)

## Contexto

Com a evolução do Velocitty para um **gerenciador de contextos e skills de IA** focado em múltiplos hubs (como `~/Projects/Workspace/*-Hub`) e agentes TUI (`agy`, `claude`, `copilot`), surgiu a dúvida arquitetural:

> Faz sentido manter um "motor de TTY próprio" ou reescrever o produto como plugin dentro de um terminal/editor já consolidado no mercado, visando máxima estabilidade a longo prazo?

## Esclarecimento Técnico da Base Atual

O Velocitty **não** implementa parser ANSI/VT100 nem alocação de PTY do zero. Ele já utiliza dois crates padrão da indústria em Rust envolvidos por uma camada fina de 686 linhas (`src/terminal_backend.rs`):

- **`alacritty_terminal = "0.26.0"`**: mesmo motor de terminal virtual, grid, alt-screen, scrollback e `TermMode` usado pelo Alacritty e pelo Zed.
- **`portable-pty = "0.9.0"`**: mesma camada multiplataforma de PTY usada pelo WezTerm.
- **`gpui = "0.3.0"`**: UI nativa em Metal (macOS) da equipe do Zed, em processo único.

A superfície de código de terminal específica do Velocitty resume-se a `src/terminal_backend.rs` (~686 linhas) e `src/terminal_view.rs` (~2,200 linhas), enquanto toda a inteligência de contextos, hubs, skills e specs vive isolada e sem dependências de UI em `src/ai_contexts.rs`.

## Alternativas Avaliadas

### 1. Plugin / Extensão no VS Code (`vscode.window.createTerminal`)
- **Bloqueios estruturais:** A API pública `Terminal` do VS Code expõe apenas `sendText(text, addNewline)` sem acesso a `TermMode` (`ALT_SCREEN`, `BRACKETED_PASTE`, `DA1`, `CPR`) e sem garantia de encapsulamento `\x1b[200~...\x1b[201~`. Em testes empíricos com PTY real neste ambiente, o `claude` descarta texto sem bracketed paste (`0` chars recebidos com `bracketed=False`, vs `110` chars preservados com `bracketed=True`).
- **UX de Workspace/Hub:** O VS Code não permite substituir a tab bar horizontal por uma lista de sessões filtradas por Hub com estado próprio, e trocar de pasta raiz força recarga de janela ou perda de isolamento por Hub.

### 2. Plugin Lua no WezTerm / Script no Kitty / Extensão Ghostty
- **Bloqueios estruturais:** Nenhum desses terminais oferece API nativa de widgets GUI acoplada em árvore (sidebar fixa estilo VS Code Explorer com seções colapsáveis, busca reativa, badges de contexto, modais de Skill Launcher, seletor segmentado `agy | claude | copilot` e drawer de `AGENTS.md`/`CLAUDE.md`/`CONTEXT.md`).
- **Workarounds instáveis:** Plugins teriam que recorrer a overlays desenhados em células de texto, WebViews separadas ou panes auxiliares via IPC, sem integração nativa de mouse/teclado com a barra de sessões.

### 3. Plugin em Multiplexadores TUI (`tmux`, `Zellij` WASM)
- **Bloqueios estruturais:** Ambos operam dentro de outro emulador de terminal (duplo PTY), limitados a grid de caracteres. Isso degrada TUIs pesadas como `agy`, `claude` e `copilot` (renderização de fontes, mouse wheel vs scrollback, seleção/cópia nativa, bracketed paste aninhado e latência de reflow).

### 4. Manter a arquitetura atual (Rust + `gpui` + `alacritty_terminal` + `portable-pty`)
- **Estabilidade a longo prazo:** O núcleo pesado (VT + PTY) já é mantido pelas comunidades de Alacritty, Zed e WezTerm; o Velocitty herda upstream bugfixes de terminal atualizando `Cargo.lock`, enquanto controla 100% do ciclo de vida do PTY.
- **Recursos críticos viabilizados:** Detecção determinística de prontidão dos agentes (`ALT_SCREEN | BRACKETED_PASTE` + resposta `DA1`/`CPR`), envio de mensagem como rascunho editável sem `\r`, reuso seguro de shell ocioso (`classify_pty` + `prompt_looks_empty`), e isolamento estrito entre sessões efêmeras de IA e abas customizadas (`tabs.json`).
- **Portabilidade futura:** Como `src/ai_contexts.rs` não depende de GPUI nem de Alacritty, é possível no futuro trocar apenas o adaptador de backend em `src/terminal_backend.rs` (por exemplo para `libghostty-vt` quando maduro/estável em Rust) sem reescrever o gerenciador de contextos.

## Decisão

**Manter** a arquitetura autônoma em Rust (`gpui` + `alacritty_terminal` + `portable-pty`), sem reescrever o produto como plugin dentro de VS Code, WezTerm, Kitty ou Zellij/tmux.

## Consequências

- **Positivas:** Controle total de `TermMode`, bracketed paste (essencial para rascunhos em `claude`, `agy` e `copilot`), sidebar fixa estilo VS Code com performance nativa em Metal e zero fricção de multi-workspace.
- **Compromissos aceitos:** Manutenção ocasional de atualizações de `gpui` / `alacritty_terminal` e ajustes de input nativo macOS (ex.: IME e shortcuts), mitigada por suíte de testes E2E reais com `VisualTestContext` e PTYs reais.
