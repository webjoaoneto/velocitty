# Status: Sidebar Sessions Redesign (`v2.3.0`)

## Objetivo
Separar a gestão de **Sessões** (`Abertas` | `Fixas` | `Histórico`) da lista de **Contextos** na sidebar, adicionar arquivamento automático após 24h ocioso com limite de histórico (30 itens / 14 dias), ocultar o painel de **Skills** por padrão (toggle em Preferências + scan sob demanda), e entregar a versão **`2.3.0`** com app local reiniciado e PR aberto.

## Tarefas
1. [done] Criar branch `feat/sessions-sidebar-v2.3.0` e `docs/STATUS.md`
2. [done] Revisão paralela do plano (arquitetura, prontidão de implementação, escopo)
3. [done] TDD `src/workspace_sessions.rs`, `src/ai_contexts.rs`, `src/config.rs`, `src/preferences.rs`, `po/pt_BR.po` (lifecycle 24h/14d/30, `show_skills_sidebar`, `sessions_height`)
4. [done] TDD `src/terminal_view.rs` (`last_active_at_ms`, `touch_activity`)
5. [done] TDD `src/window.rs`, `src/window/context_menus.rs`, `src/ai_contexts_view.rs` (abas `Open`/`Pinned`/`History`, auto-archive 24h, lançador limpo de contextos, skills oculto por padrão + scan sob demanda, E2E)
6. [done] Revisão paralela de código (qualidade, falhas silenciosas, cobertura de testes) e correções
7. [done] Bump `v2.3.0` (`Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`), build macOS local, reiniciar `Velocitty.app`, push e PR para `main`

## Evidências de verificação
- `cargo test --locked`: **78 passed; 0 failed; 0 ignored**
- `cargo clippy --all-targets --locked`: **0 warnings novos** (apenas 6 warnings pré-existentes em `src/preferences.rs`, `src/terminal_view.rs`, `src/text_input.rs`)
- Revisões paralelas:
  - Plano: 3 revisores (`Architecture & Risks`, `Implementation Readiness`, `Scope & Simplicity`)
  - Código: 3 revisores (`Code Reviewer`, `Silent Failure Hunter`, `Test Analyzer`) — todos os achados de alta confiança corrigidos antes do bump `v2.3.0`

## Riscos aceitos
- `load_from` mantém `unwrap_or_default()` para compatibilidade pré-existente com arquivos de estado ausentes/corrompidos (logs/backup fora do escopo desta entrega).
- `touch_activity` é monotônico (`max(now_ms())`): um salto futuro temporário de relógio NTP segura o timestamp até o relógio alcançar.
- `archive_stale_tabs_at` fecha abas ociosas não fixadas >24h (incluindo shells puros, que não poluem o `Histórico`), preservando sempre aba ativa, abas `Working`/`Waiting`/`Error`, `Pinned` e ao menos 1 aba aberta por janela.
