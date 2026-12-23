//! Embedded assets (icons, fonts) served to gpui.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

pub struct VelocittyAssets;

const ICONS: &[(&str, &[u8])] = &[
    ("icons/pie-0.svg", include_bytes!("../data/icons/pie-0.svg")),
    ("icons/pie-1.svg", include_bytes!("../data/icons/pie-1.svg")),
    ("icons/pie-2.svg", include_bytes!("../data/icons/pie-2.svg")),
    ("icons/pie-3.svg", include_bytes!("../data/icons/pie-3.svg")),
    ("icons/pie-4.svg", include_bytes!("../data/icons/pie-4.svg")),
    ("icons/pie-5.svg", include_bytes!("../data/icons/pie-5.svg")),
    ("icons/pie-6.svg", include_bytes!("../data/icons/pie-6.svg")),
    ("icons/pie-7.svg", include_bytes!("../data/icons/pie-7.svg")),
    ("icons/pie-8.svg", include_bytes!("../data/icons/pie-8.svg")),
    ("icons/agent-claude.svg", include_bytes!("../data/icons/agent-claude.svg")),
    ("icons/agent-copilot.svg", include_bytes!("../data/icons/agent-copilot.svg")),
    ("icons/agent-agy.svg", include_bytes!("../data/icons/agent-agy.svg")),
    ("icons/agent-opencode.svg", include_bytes!("../data/icons/agent-opencode.svg")),
    ("icons/velocitty.svg", include_bytes!("../data/velocitty.svg")),
    (
        "icons/tab-new.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M3 2a2 2 0 0 0-2 2v8a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V4a2 2 0 0 0-2-2H3zm0 1.5h10a.5.5 0 0 1 .5.5v7.5h-11V4a.5.5 0 0 1 .5-.5zM7.25 5v2.25H5v1.5h2.25V11h1.5V8.75H11v-1.5H8.75V5h-1.5z"/></svg>"#,
    ),
    (
        "icons/bookmarks.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 1.5l1.95 4 4.4.64-3.18 3.1.75 4.38L8 11.55l-3.92 2.07.75-4.38-3.18-3.1 4.4-.64L8 1.5z"/></svg>"#,
    ),
    (
        "icons/overview.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="1.75" y="1.75" width="4.5" height="4.5" rx="1.25"/><rect x="9.75" y="1.75" width="4.5" height="4.5" rx="1.25"/><rect x="1.75" y="9.75" width="4.5" height="4.5" rx="1.25"/><rect x="9.75" y="9.75" width="4.5" height="4.5" rx="1.25"/></g></svg>"#,
    ),
    (
        "icons/plus.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><g fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 1v9M1 5.5h9"/></g></svg>"#,
    ),
    (
        "icons/split-vertical.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><g fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round"><rect x="0.5" y="0.5" width="10" height="10" rx="1.5"/><path d="M5.5 0.5v10"/></g></svg>"#,
    ),
    (
        "icons/split-horizontal.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><g fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round"><rect x="0.5" y="0.5" width="10" height="10" rx="1.5"/><path d="M0.5 5.5h10"/></g></svg>"#,
    ),
    (
        "icons/detach.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9l6-6M4.5 3H9v4.5"/></g></svg>"#,
    ),
    (
        "icons/reattach.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M9 3L3 9M3 4.5V9h4.5"/></g></svg>"#,
    ),
    (
        "icons/refresh.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M10 6a4 4 0 1 1-1.2-2.85L10 4.3M10 1.8v2.5H7.5"/></g></svg>"#,
    ),
    (
        "icons/menu.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M2 3.5h12v1.5H2V3.5zm0 3.75h12v1.5H2v-1.5zM2 11h12v1.5H2V11z"/></svg>"#,
    ),
    (
        "icons/close.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M4.22 3.16L8 6.94l3.78-3.78 1.06 1.06L9.06 8l3.78 3.78-1.06 1.06L8 9.06l-3.78 3.78-1.06-1.06L6.94 8 3.16 4.22l1.06-1.06z"/></svg>"#,
    ),
    (
        "icons/window-minimize.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M3.5 7.25h9v1.5h-9z"/></svg>"#,
    ),
    (
        "icons/window-maximize.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M3.5 3.5h9v9h-9v-9zm1.5 1.5v6h6V5H5z"/></svg>"#,
    ),
    (
        "icons/window-restore.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M5.5 2.5h8v8H12V4H5.5V2.5zm-3 3h8v8h-8v-8zm1.5 1.5v5h5V7H4z"/></svg>"#,
    ),
    (
        "icons/up.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 4.2L2.5 9.7l1.06 1.06L8 6.32l4.44 4.44L13.5 9.7 8 4.2z"/></svg>"#,
    ),
    (
        "icons/down.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 11.8L2.5 6.3l1.06-1.06L8 9.68l4.44-4.44L13.5 6.3 8 11.8z"/></svg>"#,
    ),
    (
        "icons/back.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M9.7 2.5L4.2 8l5.5 5.5 1.06-1.06L6.32 8l4.44-4.44L9.7 2.5z"/></svg>"#,
    ),
    (
        "icons/fullscreen-exit.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M6 2v4H2V4.5h2.5V2H6zm4 0h1.5v2.5H14V6h-4V2zM2 10h4v4H4.5v-2.5H2V10zm8 0h4v1.5h-2.5V14H10v-4z"/></svg>"#,
    ),
    (
        "icons/system-style.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M2 3a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H9v1.5h2V14H5v-1.5h2V11H3a1 1 0 0 1-1-1V3zm1.5.5v6h9v-6h-9z"/></svg>"#,
    ),
    (
        "icons/light-style.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 1.5a.75.75 0 0 1 .75.75v1.5a.75.75 0 0 1-1.5 0v-1.5A.75.75 0 0 1 8 1.5zm0 10a.75.75 0 0 1 .75.75v1.5a.75.75 0 0 1-1.5 0v-1.5A.75.75 0 0 1 8 11.5zM1.5 8a.75.75 0 0 1 .75-.75h1.5a.75.75 0 0 1 0 1.5h-1.5A.75.75 0 0 1 1.5 8zm10 0a.75.75 0 0 1 .75-.75h1.5a.75.75 0 0 1 0 1.5h-1.5A.75.75 0 0 1 11.5 8zM8 4.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z"/></svg>"#,
    ),
    (
        "icons/dark-style.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M6.2 2.1a6 6 0 1 0 7.7 7.7 5.2 5.2 0 0 1-7.7-7.7z"/></svg>"#,
    ),
    (
        "icons/prefs-appearance.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 1.5a6.5 6.5 0 1 0 0 13 1.75 1.75 0 0 0 1.65-2.33 1.25 1.25 0 0 1 1.18-1.67H12a2.5 2.5 0 0 0 2.5-2.5A6.5 6.5 0 0 0 8 1.5zm-3.25 6a1 1 0 1 1 0-2 1 1 0 0 1 0 2zm2-2.75a1 1 0 1 1 0-2 1 1 0 0 1 0 2zm3.25 0a1 1 0 1 1 0-2 1 1 0 0 1 0 2zm2 2.75a1 1 0 1 1 0-2 1 1 0 0 1 0 2z"/></svg>"#,
    ),
    (
        "icons/prefs-windows.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M2.5 2A1.5 1.5 0 0 0 1 3.5v9A1.5 1.5 0 0 0 2.5 14h11a1.5 1.5 0 0 0 1.5-1.5v-9A1.5 1.5 0 0 0 13.5 2h-11zm0 1.5h11v2h-11v-2zm0 3.5h11v5.5h-11V7z"/></svg>"#,
    ),
    (
        "icons/prefs-scrolling.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 1.5l3 3H5l3-3zm0 13l-3-3h6l-3 3zM3 7.25h7.5v1.5H3v-1.5zm10-1.75a1 1 0 0 1 1 1v3a1 1 0 0 1-2 0v-3a1 1 0 0 1 1-1z"/></svg>"#,
    ),
    (
        "icons/prefs-shell.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M2.5 2A1.5 1.5 0 0 0 1 3.5v9A1.5 1.5 0 0 0 2.5 14h11a1.5 1.5 0 0 0 1.5-1.5v-9A1.5 1.5 0 0 0 13.5 2h-11zm0 1.5h11v9h-11v-9zm1.72 2.22a.75.75 0 0 1 1.06 0l2 2a.75.75 0 0 1 0 1.06l-2 2a.75.75 0 1 1-1.06-1.06L5.69 8.25 4.22 6.78a.75.75 0 0 1 0-1.06zM8.25 10h3.5a.75.75 0 0 1 0 1.5h-3.5a.75.75 0 0 1 0-1.5z"/></svg>"#,
    ),
];

impl AssetSource for VelocittyAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}
