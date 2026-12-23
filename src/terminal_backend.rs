//! PTY and terminal emulator backend.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use alacritty_terminal::event::{Event as AlacEvent, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::search::RegexSearch;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode, test::TermSize};
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use async_channel::{Receiver, Sender};
use parking_lot::Mutex;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::config::Settings;
use crate::palette::PaletteScheme;
use crate::shell::{default_shell, existing_directory, process_cwd};

#[derive(Debug, Clone)]
pub enum BackendEvent {
    Wakeup,
    Bell,
    Title(Option<String>),
    ClipboardStore(String),
    ChildExited,
}

#[derive(Clone)]
pub struct Proxy {
    tx: Sender<BackendEvent>,
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    scheme: Arc<Mutex<PaletteScheme>>,
}

impl Proxy {
    fn write_pty(&self, bytes: &[u8]) {
        if let Some(writer) = self.writer.lock().as_mut() {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }
}

impl EventListener for Proxy {
    fn send_event(&self, event: AlacEvent) {
        match event {
            AlacEvent::Wakeup => {
                let _ = self.tx.try_send(BackendEvent::Wakeup);
            }
            AlacEvent::Bell => {
                let _ = self.tx.try_send(BackendEvent::Bell);
            }
            AlacEvent::Title(title) => {
                let _ = self.tx.try_send(BackendEvent::Title(Some(title)));
            }
            AlacEvent::ResetTitle => {
                let _ = self.tx.try_send(BackendEvent::Title(None));
            }
            AlacEvent::ClipboardStore(_, text) => {
                let _ = self.tx.try_send(BackendEvent::ClipboardStore(text));
            }
            AlacEvent::PtyWrite(text) => {
                self.write_pty(text.as_bytes());
            }
            AlacEvent::ColorRequest(index, formatter) => {
                let color = self.scheme.lock().color_for_index(index);
                if let Some(c) = color {
                    let response = formatter(Rgb {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                    });
                    self.write_pty(response.as_bytes());
                }
            }
            AlacEvent::Exit | AlacEvent::ChildExit(_) => {
                let _ = self.tx.try_send(BackendEvent::ChildExited);
            }
            AlacEvent::MouseCursorDirty
            | AlacEvent::CursorBlinkingChange
            | AlacEvent::ClipboardLoad(_, _)
            | AlacEvent::TextAreaSizeRequest(_) => {}
        }
    }
}

pub struct TerminalBackend {
    pub term: Arc<Mutex<Term<Proxy>>>,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    scheme: Arc<Mutex<PaletteScheme>>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    pub event_rx: Receiver<BackendEvent>,
    pub shell_pid: Option<u32>,
    pub pty_fd: Option<i32>,
    pub cols: u16,
    pub rows: u16,
}

impl TerminalBackend {
    pub fn spawn(
        settings: &Settings,
        scheme: &PaletteScheme,
        command: Option<&[String]>,
        cwd: Option<&str>,
        extra_env: &[(&str, &str)],
    ) -> Result<Self, String> {
        let cols = settings.default_columns;
        let rows = settings.default_rows;

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("openpty failed: {e}"))?;

        let (program, args) = build_command(settings, command);
        let mut cmd = CommandBuilder::new(&program);
        for arg in args {
            cmd.arg(arg);
        }
        let start_dir = existing_directory(cwd);
        cmd.cwd(start_dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("COLORFGBG", if scheme.is_dark { "15;0" } else { "0;15" });
        cmd.env("PROMPT_DIRTRIM", settings.prompt_folders.to_string());
        #[cfg(target_os = "macos")]
        cmd.env("TERM_PROGRAM", "Velocitty");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("failed to spawn {program}: {e}"))?;
        drop(pair.slave);

        let shell_pid = child.process_id();
        #[cfg(unix)]
        let pty_fd = pair.master.as_raw_fd();
        #[cfg(not(unix))]
        let pty_fd = None;

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("failed to clone pty reader: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("failed to take pty writer: {e}"))?;

        let writer = Arc::new(Mutex::new(Some(writer)));
        let shared_scheme = Arc::new(Mutex::new(scheme.clone()));
        let (event_tx, event_rx) = async_channel::unbounded();
        let proxy = Proxy {
            tx: event_tx.clone(),
            writer: writer.clone(),
            scheme: shared_scheme.clone(),
        };

        let term_config = TermConfig {
            scrolling_history: if settings.limit_scrollback {
                settings.scrollback_lines
            } else {
                100_000
            },
            ..TermConfig::default()
        };
        let size = TermSize::new(cols as usize, rows as usize);
        let term = Arc::new(Mutex::new(Term::new(term_config, &size, proxy)));

        let term_for_thread = term.clone();
        let tx_for_thread = event_tx;
        thread::Builder::new()
            .name("velocitty-pty-reader".into())
            .spawn(move || {
                let mut parser: Processor = Processor::new();
                let mut buf = [0u8; 32 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut guard = term_for_thread.lock();
                            parser.advance(&mut *guard, &buf[..n]);
                            drop(guard);
                            let _ = tx_for_thread.try_send(BackendEvent::Wakeup);
                        }
                        Err(_) => break,
                    }
                }
                let _ = tx_for_thread.try_send(BackendEvent::ChildExited);
            })
            .map_err(|e| format!("failed to spawn pty reader thread: {e}"))?;

        Ok(Self {
            term,
            master: Arc::new(Mutex::new(pair.master)),
            writer,
            scheme: shared_scheme,
            child: Arc::new(Mutex::new(child)),
            event_rx,
            shell_pid,
            pty_fd,
            cols,
            rows,
        })
    }

    pub fn set_scheme(&self, scheme: PaletteScheme) {
        *self.scheme.lock() = scheme;
    }

    pub fn write_bytes(&self, bytes: &[u8]) {
        if let Some(writer) = self.writer.lock().as_mut() {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell_width: u16, cell_height: u16) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let _ = self.master.lock().resize(PtySize {
            rows,
            cols,
            pixel_width: cols.saturating_mul(cell_width),
            pixel_height: rows.saturating_mul(cell_height),
        });
        let size = TermSize::new(cols as usize, rows as usize);
        self.term.lock().resize(size);
    }

    pub fn apply_settings(&self, settings: &Settings) {
        let mut term = self.term.lock();
        let config = TermConfig {
            scrolling_history: if settings.limit_scrollback {
                settings.scrollback_lines
            } else {
                100_000
            },
            ..TermConfig::default()
        };
        term.set_options(config);
    }

    pub fn scroll_display(&self, delta_lines: i32) {
        if delta_lines == 0 {
            return;
        }
        self.term.lock().scroll_display(Scroll::Delta(delta_lines));
    }

    pub fn scroll_to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string()
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let top = term.topmost_line();
        let bottom = term.bottommost_line();
        let last_col = term.last_column();
        let mut sel = Selection::new(
            SelectionType::Simple,
            Point::new(top, Column(0)),
            Side::Left,
        );
        sel.update(Point::new(bottom, last_col), Side::Right);
        term.selection = Some(sel);
    }

    pub fn start_selection(&self, point: Point, side: Side, ty: SelectionType) {
        let mut term = self.term.lock();
        term.selection = Some(Selection::new(ty, point, side));
    }

    pub fn update_selection(&self, point: Point, side: Side) {
        let mut term = self.term.lock();
        if let Some(sel) = term.selection.as_mut() {
            sel.update(point, side);
        }
    }

    pub fn current_cwd(&self) -> Option<PathBuf> {
        self.shell_pid.and_then(process_cwd)
    }

    pub fn cursor_grid_point(&self) -> Point {
        self.term.lock().grid().cursor.point
    }

    pub fn rows_text(&self, start_line: Line, end_line: Line) -> String {
        let term = self.term.lock();
        let start_clamped = start_line.grid_clamp(&*term, Boundary::Grid);
        let end_clamped = end_line.grid_clamp(&*term, Boundary::Grid);
        if start_clamped > end_clamped {
            return String::new();
        }
        let last_col = term.last_column();
        term.bounds_to_string(
            Point::new(start_clamped, Column(0)),
            Point::new(end_clamped, last_col),
        )
        .trim_end()
        .to_string()
    }

    pub fn search(
        &self,
        pattern: &str,
        backwards: bool,
        wrap: bool,
        step_from_selection: bool,
    ) -> Option<(Point, Point)> {
        let mut term = self.term.lock();
        search_term(&mut term, pattern, backwards, wrap, step_from_selection)
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn hangup(&self) {
        *self.writer.lock() = None;
        #[cfg(unix)]
        {
            if let Some(fd) = self.pty_fd {
                let pgid = unsafe { libc::tcgetpgrp(fd) };
                if pgid > 0 {
                    unsafe { libc::killpg(pgid, libc::SIGHUP) };
                }
            }
            if let Some(pid) = self.shell_pid {
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGHUP) };
            }
        }
        let _ = self.child.lock().kill();
    }
}

impl Drop for TerminalBackend {
    fn drop(&mut self) {
        self.hangup();
    }
}

fn search_term<T: EventListener>(
    term: &mut Term<T>,
    pattern: &str,
    backwards: bool,
    wrap: bool,
    step_from_selection: bool,
) -> Option<(Point, Point)> {
    let mut regex = RegexSearch::new(pattern).ok()?;
    let direction = if backwards {
        Direction::Left
    } else {
        Direction::Right
    };
    let top_origin = Point::new(term.topmost_line(), Column(0));
    let bottom_origin = Point::new(term.bottommost_line(), term.last_column());

    let origin = if step_from_selection {
        match term.selection.as_ref().and_then(|s| s.to_range(&*term)) {
            Some(r) if backwards => {
                if r.start == top_origin {
                    if !wrap {
                        return None;
                    }
                    bottom_origin
                } else {
                    r.start.sub(&*term, Boundary::Grid, 1)
                }
            }
            Some(r) => {
                if r.end == bottom_origin {
                    if !wrap {
                        return None;
                    }
                    top_origin
                } else {
                    r.end.add(&*term, Boundary::Grid, 1)
                }
            }
            None => {
                if backwards {
                    bottom_origin
                } else {
                    top_origin
                }
            }
        }
    } else if backwards {
        bottom_origin
    } else {
        top_origin
    };

    let found = term.search_next(&mut regex, origin, direction, Side::Left, None)?;
    let start = *found.start();
    let end = *found.end();
    if !wrap {
        if backwards && start > origin {
            return None;
        }
        if !backwards && start < origin {
            return None;
        }
    }
    term.scroll_to_point(start);
    let mut sel = Selection::new(SelectionType::Simple, start, Side::Left);
    sel.update(end, Side::Right);
    term.selection = Some(sel);
    Some((start, end))
}

fn build_command(settings: &Settings, command: Option<&[String]>) -> (String, Vec<String>) {
    if let Some(cmd) = command
        && let Some((program, rest)) = cmd.split_first()
    {
        return (program.clone(), rest.to_vec());
    }
    let configured = settings.shell.trim();
    let shell = if !configured.is_empty()
        && (PathBuf::from(configured).exists()
            || (!configured.contains('/') && !configured.contains('\\')))
    {
        configured.to_string()
    } else {
        default_shell()
    };
    #[cfg(target_os = "macos")]
    {
        // Login shell on macOS so Homebrew/PATH in .zprofile/.bash_profile are initialized
        let base = PathBuf::from(&shell)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if matches!(base.as_str(), "zsh" | "bash" | "fish") {
            return (shell, vec!["-l".to_string()]);
        }
    }
    (shell, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn pty_spawns_and_captures_output() {
        let settings = Settings::default();
        #[cfg(unix)]
        let cmd = vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "printf 'VELOCITTY_OK\\n'".to_string(),
        ];
        #[cfg(windows)]
        let cmd = vec![
            "cmd.exe".to_string(),
            "/C".to_string(),
            "echo VELOCITTY_OK".to_string(),
        ];

        let palettes = crate::palette::load_all_palettes();
        let mint = palettes.iter().find(|p| p.id == "Mint").unwrap();
        let backend = TerminalBackend::spawn(&settings, &mint.dark, Some(&cmd), None, &[])
            .expect("PTY spawn should succeed");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_output = false;
        while Instant::now() < deadline {
            if backend.event_rx.try_recv().is_ok() {
                let text = backend.rows_text(Line(0), Line(5));
                if text.contains("VELOCITTY_OK") {
                    saw_output = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_output, "expected VELOCITTY_OK in terminal grid");
    }

    #[cfg(unix)]
    #[test]
    fn pty_exports_colorfgbg_matching_scheme() {
        let settings = Settings::default();
        let palettes = crate::palette::load_all_palettes();
        let mint = palettes.iter().find(|p| p.id == "Mint").unwrap();

        for (scheme, expected) in [
            (&mint.light, "COLORFGBG=0;15"),
            (&mint.dark, "COLORFGBG=15;0"),
        ] {
            let cmd = vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "printf 'COLORFGBG=%s\\n' \"$COLORFGBG\"".to_string(),
            ];
            let backend = TerminalBackend::spawn(&settings, scheme, Some(&cmd), None, &[])
                .expect("PTY spawn should succeed");

            let deadline = Instant::now() + Duration::from_secs(3);
            let mut saw_output = false;
            while Instant::now() < deadline {
                if backend.event_rx.try_recv().is_ok() {
                    let text = backend.rows_text(Line(0), Line(5));
                    if text.contains(expected) {
                        saw_output = true;
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(saw_output, "expected {expected} in terminal grid");
        }
    }

    struct VecWriter(Arc<Mutex<Vec<u8>>>);
    impl Write for VecWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn color_request_replies_with_active_scheme_and_updates_dynamically() {
        let palettes = crate::palette::load_all_palettes();
        let mint = palettes.iter().find(|p| p.id == "Mint").unwrap();

        let (tx, _rx) = async_channel::unbounded();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let writer: Arc<Mutex<Option<Box<dyn Write + Send>>>> =
            Arc::new(Mutex::new(Some(Box::new(VecWriter(captured.clone())))));
        let shared_scheme = Arc::new(Mutex::new(mint.light.clone()));
        let proxy = Proxy {
            tx,
            writer,
            scheme: shared_scheme.clone(),
        };

        let mut term = Term::new(TermConfig::default(), &TermSize::new(80, 24), proxy);
        let mut processor: Processor = Processor::new();

        // Query OSC 10 (fg) and OSC 11 (bg) under light scheme (#2e3436 / #f8f8f9)
        processor.advance(&mut term, b"\x1b]10;?\x07\x1b]11;?\x07");
        let light_reply = String::from_utf8(captured.lock().clone()).unwrap();
        assert_eq!(
            light_reply,
            "\x1b]10;rgb:2e2e/3434/3636\x07\x1b]11;rgb:f8f8/f8f8/f9f9\x07"
        );

        // Switch scheme to dark (#f6f5f4 / #29292e) and re-query
        captured.lock().clear();
        *shared_scheme.lock() = mint.dark.clone();
        processor.advance(&mut term, b"\x1b]10;?\x07\x1b]11;?\x07");
        let dark_reply = String::from_utf8(captured.lock().clone()).unwrap();
        assert_eq!(
            dark_reply,
            "\x1b]10;rgb:f6f6/f5f5/f4f4\x07\x1b]11;rgb:2929/2929/2e2e\x07"
        );
    }

    #[derive(Clone)]
    struct NoopListener;
    impl EventListener for NoopListener {}

    fn feed_term(cols: usize, lines: usize, input: &[u8]) -> Term<NoopListener> {
        let mut term = Term::new(
            TermConfig::default(),
            &TermSize::new(cols, lines),
            NoopListener,
        );
        let mut processor: Processor = Processor::new();
        processor.advance(&mut term, input);
        term
    }

    #[test]
    fn search_steps_backwards_and_forwards_without_getting_stuck() {
        let mut term = feed_term(20, 5, b"foo one\r\nfoo two\r\nfoo three\r\n");

        let first = search_term(&mut term, "foo", true, true, false).unwrap();
        assert_eq!(first.0.line, Line(2));

        let second = search_term(&mut term, "foo", true, true, true).unwrap();
        assert_eq!(second.0.line, Line(1));

        let third = search_term(&mut term, "foo", true, true, true).unwrap();
        assert_eq!(third.0.line, Line(0));

        // Wrap around backwards
        let wrapped = search_term(&mut term, "foo", true, true, true).unwrap();
        assert_eq!(wrapped.0.line, Line(2));

        // Step forwards from line 0
        let _ = search_term(&mut term, "foo", false, true, false).unwrap();
        let next = search_term(&mut term, "foo", false, true, true).unwrap();
        assert_eq!(next.0.line, Line(1));
    }

    #[test]
    fn search_at_last_column_does_not_panic_and_respects_nowrap() {
        // 10 columns wide: "aaaaaaafoo" puts "foo" at cols 7..=9 (last_column = 9)
        let mut term = feed_term(10, 3, b"aaaaaaafoo\r\nbar\r\n");

        let found = search_term(&mut term, "foo", false, false, false).unwrap();
        assert_eq!(found.0, Point::new(Line(0), Column(7)));
        assert_eq!(found.1, Point::new(Line(0), Column(9)));

        // Stepping forward from last_column must not panic with out-of-bounds column
        assert!(search_term(&mut term, "foo", false, false, true).is_none());
        assert!(search_term(&mut term, "foo", false, true, true).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn pty_supports_no_gatilho_staging_before_submit() {
        let settings = Settings::default();
        let palettes = crate::palette::load_all_palettes();
        let mint = palettes.iter().find(|p| p.id == "Mint").unwrap();
        let cmd = vec!["/bin/sh".to_string()];
        let backend = TerminalBackend::spawn(&settings, &mint.dark, Some(&cmd), None, &[])
            .expect("PTY spawn should succeed");

        // Wait briefly for the initial shell prompt to settle
        std::thread::sleep(Duration::from_millis(150));
        while backend.event_rx.try_recv().is_ok() {}

        // Stage command WITHOUT '\r' (No Gatilho); format keeps literal distinct from evaluated output
        let staged = "printf 'STAGED_%s_OK\\n' 'TRIGGER'";
        backend.write_bytes(staged.as_bytes());
        std::thread::sleep(Duration::from_millis(150));
        while backend.event_rx.try_recv().is_ok() {}
        let before_enter = backend.rows_text(Line(0), Line(8));
        assert!(
            before_enter.contains("STAGED_%s_OK"),
            "expected staged command to appear on prompt line; grid was: {before_enter}"
        );
        assert!(
            !before_enter.contains("STAGED_TRIGGER_OK"),
            "command must remain staged without executing before Enter; grid was: {before_enter}"
        );

        // Now press Enter ('\r') and verify execution
        backend.write_bytes(b"\r");
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut executed = false;
        while Instant::now() < deadline {
            if backend.event_rx.try_recv().is_ok() {
                let text = backend.rows_text(Line(0), Line(8));
                if text.contains("STAGED_TRIGGER_OK") {
                    executed = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(executed, "expected staged command to execute after Enter");
    }

    #[cfg(unix)]
    #[test]
    fn pty_detects_alt_screen_bracketed_paste_and_receives_draft_without_submit() {
        let settings = Settings::default();
        let palettes = crate::palette::load_all_palettes();
        let mint = palettes.iter().find(|p| p.id == "Mint").unwrap();
        let cmd = vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "printf '\\033[?1049h\\033[?2004h'; exec cat".to_string(),
        ];
        let backend = TerminalBackend::spawn(&settings, &mint.dark, Some(&cmd), None, &[])
            .expect("PTY spawn should succeed");

        let ready_deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            while backend.event_rx.try_recv().is_ok() {}
            if backend
                .mode()
                .contains(TermMode::ALT_SCREEN | TermMode::BRACKETED_PASTE)
            {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            ready,
            "expected ALT_SCREEN | BRACKETED_PASTE mode; got {:?}",
            backend.mode()
        );

        let draft = "Use the skill loki: ";
        backend.write_bytes(b"\x1b[200~");
        backend.write_bytes(draft.as_bytes());
        backend.write_bytes(b"\x1b[201~");

        let read_deadline = Instant::now() + Duration::from_secs(3);
        let mut received = false;
        let mut grid = String::new();
        while Instant::now() < read_deadline {
            while backend.event_rx.try_recv().is_ok() {}
            grid = backend.rows_text(Line(0), Line(8));
            if grid.contains("Use the skill loki:")
                && backend
                    .mode()
                    .contains(TermMode::ALT_SCREEN | TermMode::BRACKETED_PASTE)
            {
                received = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            received,
            "expected bracketed-paste draft in ALT_SCREEN grid; got:\n{grid}"
        );
    }
}
