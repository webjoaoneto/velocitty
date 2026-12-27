//! Token/context stats for the agent footer, read incrementally from a JSONL transcript (Claude Code, Copilot CLI or the OpenCode plugin's usage log).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[derive(Default)]
pub struct TranscriptStats {
    path: Option<String>,
    offset: u64,
    /// message id -> (billed input + output tokens). Streaming writes the same id repeatedly.
    per_message: HashMap<String, u64>,
    pub model: Option<String>,
    /// Prompt size of the latest assistant turn (input + cache read + cache creation).
    pub context_tokens: u64,
    session: Option<String>,
}

impl TranscriptStats {
    pub fn session_tokens(&self) -> u64 {
        self.per_message.values().sum()
    }

    /// Context window of the current model. ponytail: assumes 200k unless the id says 1m.
    pub fn context_limit(&self) -> u64 {
        match &self.model {
            Some(m) if m.to_ascii_lowercase().contains("1m") => 1_000_000,
            _ => 200_000,
        }
    }

    /// Reads bytes appended since the last call. Returns true when something changed.
    pub fn refresh(&mut self, path: &str) -> bool {
        if self.path.as_deref() != Some(path) {
            *self = Self {
                path: Some(path.to_string()),
                ..Self::default()
            };
        }
        let Ok(mut f) = File::open(path) else {
            return false;
        };
        let Ok(len) = f.metadata().map(|m| m.len()) else {
            return false;
        };
        if len < self.offset {
            self.offset = 0;
            self.per_message.clear();
        }
        if len == self.offset || f.seek(SeekFrom::Start(self.offset)).is_err() {
            return false;
        }
        let mut buf = Vec::new();
        if f.take(len - self.offset).read_to_end(&mut buf).is_err() {
            return false;
        }
        // Only consume complete lines; a partially written last line is read next time.
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else {
            return false;
        };
        self.offset += end as u64 + 1;
        let mut changed = false;
        for line in buf[..end].split(|&b| b == b'\n') {
            changed |= self.apply_line(line);
        }
        changed
    }

    /// Copilot CLI: `session.usage_record` carries per-call token counts.
    fn apply_copilot(&mut self, v: &serde_json::Value) -> bool {
        let Some(u) = v.get("data").and_then(|d| d.get("usage")) else {
            return false;
        };
        let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        self.context_tokens = n("inputTokens");
        if let Some(m) = u.get("model").and_then(|m| m.as_str()) {
            self.model = Some(m.to_string());
        }
        let id = v
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("")
            .to_string();
        let cached = n("cacheReadTokens");
        self.per_message.insert(
            id,
            n("inputTokens").saturating_sub(cached) + n("outputTokens"),
        );
        true
    }

    /// OpenCode: one `opencode.usage` line per step, written by the velocitty-status plugin.
    fn apply_opencode(&mut self, v: &serde_json::Value) -> bool {
        let Some(t) = v.get("tokens") else {
            return false;
        };
        let n = |x: Option<&serde_json::Value>| x.and_then(|x| x.as_u64()).unwrap_or(0);
        let cache = t.get("cache");
        let (input, output) = (n(t.get("input")), n(t.get("output")));
        let (cache_read, cache_write) = (
            n(cache.and_then(|c| c.get("read"))),
            n(cache.and_then(|c| c.get("write"))),
        );
        let session = v.get("sessionID").and_then(|s| s.as_str());
        if session.is_some() && self.session.as_deref() != session {
            self.session = session.map(str::to_string);
            self.per_message.clear();
        }
        if let Some(m) = v.get("model").and_then(|m| m.as_str()) {
            self.model = Some(m.to_string());
        }
        self.context_tokens = input + cache_read + cache_write;
        let id = v
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("")
            .to_string();
        self.per_message.insert(id, input + cache_write + output);
        true
    }

    /// Context usage 0..=100, None until a turn has been read.
    pub fn context_pct(&self) -> Option<u8> {
        (self.context_tokens > 0)
            .then(|| (self.context_tokens * 100 / self.context_limit()).min(100) as u8)
    }

    fn apply_line(&mut self, line: &[u8]) -> bool {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else {
            return false;
        };
        match v.get("type").and_then(|t| t.as_str()) {
            Some("assistant") => {}
            Some("session.usage_record") => return self.apply_copilot(&v),
            Some("opencode.usage") => return self.apply_opencode(&v),
            _ => return false,
        }
        let Some(msg) = v.get("message") else {
            return false;
        };
        let Some(usage) = msg.get("usage") else {
            return false;
        };
        let n = |k: &str| usage.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        let (input, cache_read, cache_new, output) = (
            n("input_tokens"),
            n("cache_read_input_tokens"),
            n("cache_creation_input_tokens"),
            n("output_tokens"),
        );
        if let Some(model) = msg.get("model").and_then(|m| m.as_str())
            && model != "<synthetic>"
        {
            self.model = Some(model.to_string());
        }
        self.context_tokens = input + cache_read + cache_new;
        if let Some(id) = msg.get("id").and_then(|i| i.as_str()) {
            self.per_message
                .insert(id.to_string(), input + cache_new + output);
        }
        true
    }
}

pub fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.0}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_usage_resets_on_session_switch() {
        let mut s = TranscriptStats::default();
        let a = br#"{"type":"opencode.usage","sessionID":"ses_a","id":"m1","model":"qwen","tokens":{"input":590,"output":10,"reasoning":12,"cache":{"read":99400,"write":0}}}"#;
        assert!(s.apply_line(a));
        assert_eq!(s.context_pct(), Some(49));
        assert_eq!(s.session_tokens(), 600);
        assert_eq!(s.model.as_deref(), Some("qwen"));
        let b = br#"{"type":"opencode.usage","sessionID":"ses_b","id":"m2","tokens":{"input":100,"output":5,"cache":{"read":0,"write":0}}}"#;
        assert!(s.apply_line(b));
        assert_eq!(s.session_tokens(), 105);
    }

    #[test]
    fn copilot_usage_record() {
        let mut s = TranscriptStats::default();
        let l = br#"{"type":"session.usage_record","id":"x","data":{"usage":{"model":"gpt","inputTokens":100000,"outputTokens":50,"cacheReadTokens":99000}}}"#;
        assert!(s.apply_line(l));
        assert_eq!(s.context_pct(), Some(50));
        assert_eq!(s.session_tokens(), 1050);
    }

    #[test]
    fn reads_incrementally_and_dedupes_streamed_messages() {
        let path =
            std::env::temp_dir().join(format!("velocitty-footer-{}.jsonl", std::process::id()));
        let l1 = r#"{"type":"assistant","message":{"id":"a","model":"claude-opus-5-5","usage":{"input_tokens":2,"cache_read_input_tokens":1000,"cache_creation_input_tokens":100,"output_tokens":5}}}"#;
        let l1b = r#"{"type":"assistant","message":{"id":"a","model":"claude-opus-5-5","usage":{"input_tokens":2,"cache_read_input_tokens":1000,"cache_creation_input_tokens":100,"output_tokens":50}}}"#;
        std::fs::write(
            &path,
            format!("{l1}\n{l1b}\n{{\"type\":\"user\"}}\n{{\"type\":\"assis"),
        )
        .unwrap();
        let p = path.to_str().unwrap();
        let mut s = TranscriptStats::default();
        assert!(s.refresh(p));
        assert_eq!(s.context_tokens, 1102);
        assert_eq!(s.session_tokens(), 2 + 100 + 50);
        assert_eq!(s.model.as_deref(), Some("claude-opus-5-5"));
        assert!(!s.refresh(p), "partial line must not be consumed");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn formats_tokens() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(131_000), "131k");
        assert_eq!(fmt_tokens(1_500_000), "1.5M");
    }
}
