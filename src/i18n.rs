//! Translation lookup from the bundled .po catalogs.

use std::collections::HashMap;
use std::sync::OnceLock;

static PO_FILES: &[(&str, &str)] = &[
    ("af", include_str!("../po/af.po")),
    ("ban", include_str!("../po/ban.po")),
    ("bg", include_str!("../po/bg.po")),
    ("ca", include_str!("../po/ca.po")),
    ("cs", include_str!("../po/cs.po")),
    ("cy", include_str!("../po/cy.po")),
    ("da", include_str!("../po/da.po")),
    ("de", include_str!("../po/de.po")),
    ("el", include_str!("../po/el.po")),
    ("en_GB", include_str!("../po/en_GB.po")),
    ("eo", include_str!("../po/eo.po")),
    ("es", include_str!("../po/es.po")),
    ("eu", include_str!("../po/eu.po")),
    ("fi", include_str!("../po/fi.po")),
    ("fr_CA", include_str!("../po/fr_CA.po")),
    ("fr", include_str!("../po/fr.po")),
    ("gl", include_str!("../po/gl.po")),
    ("he", include_str!("../po/he.po")),
    ("hr", include_str!("../po/hr.po")),
    ("hu", include_str!("../po/hu.po")),
    ("ie", include_str!("../po/ie.po")),
    ("is", include_str!("../po/is.po")),
    ("it", include_str!("../po/it.po")),
    ("ja", include_str!("../po/ja.po")),
    ("kab", include_str!("../po/kab.po")),
    ("kk", include_str!("../po/kk.po")),
    ("ko", include_str!("../po/ko.po")),
    ("lt", include_str!("../po/lt.po")),
    ("lv", include_str!("../po/lv.po")),
    ("nl", include_str!("../po/nl.po")),
    ("nn", include_str!("../po/nn.po")),
    ("oc", include_str!("../po/oc.po")),
    ("pl", include_str!("../po/pl.po")),
    ("pt_BR", include_str!("../po/pt_BR.po")),
    ("pt", include_str!("../po/pt.po")),
    ("ro", include_str!("../po/ro.po")),
    ("ru", include_str!("../po/ru.po")),
    ("sk", include_str!("../po/sk.po")),
    ("sl", include_str!("../po/sl.po")),
    ("sr", include_str!("../po/sr.po")),
    ("sv", include_str!("../po/sv.po")),
    ("tr", include_str!("../po/tr.po")),
    ("ug", include_str!("../po/ug.po")),
    ("uk", include_str!("../po/uk.po")),
    ("zh_CN", include_str!("../po/zh_CN.po")),
    ("zh_TW", include_str!("../po/zh_TW.po")),
];

static TRANSLATIONS: OnceLock<HashMap<String, &'static str>> = OnceLock::new();

pub fn tr(msgid: &'static str) -> &'static str {
    let map = TRANSLATIONS.get_or_init(load_active_translations);
    if let Some(found) = map.get(msgid) {
        return found;
    }
    strip_mnemonic_static(msgid)
}

fn clean_mnemonic(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '_' {
            let prev_alnum = i > 0 && chars[i - 1].is_alphanumeric();
            let next_alnum = i + 1 < chars.len() && chars[i + 1].is_alphanumeric();
            if prev_alnum && next_alnum {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn strip_mnemonic_static(s: &'static str) -> &'static str {
    if !s.contains('_') {
        return s;
    }
    Box::leak(clean_mnemonic(s).into_boxed_str())
}

fn load_active_translations() -> HashMap<String, &'static str> {
    let locale = detect_locale();
    let Some(po_content) = find_po_for_locale(&locale) else {
        return HashMap::new();
    };
    let parsed = parse_po(po_content);
    let mut out = HashMap::with_capacity(parsed.len());
    for (k, v) in parsed {
        if !k.is_empty() && !v.is_empty() {
            let clean = clean_mnemonic(&v);
            let leaked: &'static str = Box::leak(clean.into_boxed_str());
            out.insert(k, leaked);
        }
    }
    out
}

fn find_po_for_locale(locale: &str) -> Option<&'static str> {
    let normalized = normalize_locale(locale);
    if normalized.is_empty()
        || normalized.starts_with("en_US")
        || normalized == "en"
        || normalized == "C"
    {
        return None;
    }
    if let Some((_, content)) = PO_FILES.iter().find(|(lang, _)| *lang == normalized) {
        return Some(content);
    }
    if let Some((base, _)) = normalized.split_once('_')
        && let Some((_, content)) = PO_FILES.iter().find(|(lang, _)| *lang == base)
    {
        return Some(content);
    }
    None
}

fn normalize_locale(raw: &str) -> String {
    let without_encoding = raw.split('.').next().unwrap_or(raw);
    let without_mod = without_encoding
        .split('@')
        .next()
        .unwrap_or(without_encoding);
    without_mod.trim().replace('-', "_")
}

fn detect_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key)
            && !val.trim().is_empty()
            && val != "C"
            && val != "POSIX"
        {
            return val;
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
        if let Ok(out) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let cleaned = line
                    .trim()
                    .trim_matches(|c| c == '"' || c == ',' || c == '(' || c == ')');
                if !cleaned.is_empty() {
                    return cleaned.to_string();
                }
            }
        }
    }

    "en_US".to_string()
}

pub fn parse_po(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut current_id: Option<String> = None;
    let mut current_str: Option<String> = None;
    enum State {
        None,
        Id,
        Str,
    }
    let mut state = State::None;

    let flush = |id: &mut Option<String>,
                 str_val: &mut Option<String>,
                 map: &mut HashMap<String, String>| {
        if let (Some(k), Some(v)) = (id.take(), str_val.take())
            && !k.is_empty()
            && !v.is_empty()
        {
            map.insert(k, v);
        }
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut current_id, &mut current_str, &mut map);
            state = State::None;
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("msgid ") {
            flush(&mut current_id, &mut current_str, &mut map);
            current_id = Some(unquote_po_string(rest));
            state = State::Id;
        } else if let Some(rest) = trimmed.strip_prefix("msgstr ") {
            current_str = Some(unquote_po_string(rest));
            state = State::Str;
        } else if trimmed.starts_with('"') {
            let chunk = unquote_po_string(trimmed);
            match state {
                State::Id => {
                    if let Some(id) = current_id.as_mut() {
                        id.push_str(&chunk);
                    }
                }
                State::Str => {
                    if let Some(s) = current_str.as_mut() {
                        s.push_str(&chunk);
                    }
                }
                State::None => {}
            }
        }
    }
    flush(&mut current_id, &mut current_str, &mut map);
    map
}

fn unquote_po_string(s: &str) -> String {
    let trimmed = s.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(trimmed);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn po_files_parse_pt_br_cleanly() {
        let content = find_po_for_locale("pt_BR.UTF-8").expect("pt_BR.po should match");
        let parsed = parse_po(content);
        assert_eq!(parsed.get("New Tab").map(String::as_str), Some("Nova Aba"));
        assert_eq!(
            parsed.get("Preferences").map(String::as_str),
            Some("Preferências")
        );
        assert_eq!(
            parsed.get("Custom Tabs").map(String::as_str),
            Some("Abas customizadas")
        );
    }

    #[test]
    fn all_po_files_are_valid() {
        assert_eq!(PO_FILES.len(), 46);
        let mut translated_count = 0;
        for (_lang, content) in PO_FILES {
            let parsed = parse_po(content);
            if !parsed.is_empty() {
                translated_count += 1;
            }
        }
        assert!(translated_count > 10);
    }
}
