//! Installs and reads agent hook status files (Claude, Copilot, OpenCode, Antigravity) used by the sidebar.

use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::config::{home_dir, state_dir};

pub const ENV_TAB_ID: &str = "VELOCITTY_TAB_ID";
pub const ENV_STATUS_FILE: &str = "VELOCITTY_STATUS_FILE";
const HOOK_MARKER: &str = "agent-hook";
const MAX_STDIN_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookActivityState {
    Working,
    Waiting,
    Done,
    Error,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookStatusPayload {
    pub state: HookActivityState,
    pub event: String,
    pub updated_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_hint: Option<String>,
    /// Claude Code sends this on every hook event; used by the agent footer for token stats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

pub fn status_file_for_tab(tab_id: u64) -> PathBuf {
    state_dir()
        .join("agent_hooks")
        .join(format!("tab-{tab_id}.json"))
}

pub fn read_tab_hook_status(path: &Path) -> Option<HookStatusPayload> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn opencode_usage_file(status_path: &Path) -> PathBuf {
    status_path.with_extension("opencode.jsonl")
}

pub fn cleanup_tab_hook_status(path: &Path) {
    for target in [path.to_path_buf(), opencode_usage_file(path)] {
        if let Err(err) = fs::remove_file(&target)
            && err.kind() != io::ErrorKind::NotFound
        {
            eprintln!(
                "velocitty: failed to remove hook status {}: {err}",
                target.display()
            );
        }
    }
}

pub fn map_event_to_state(event_name: &str, payload: Option<&Value>) -> Option<HookActivityState> {
    let normalized = event_name.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "userpromptsubmit"
        | "userpromptsubmitted"
        | "pretooluse"
        | "posttooluse"
        | "preinvocation"
        | "session.execution.started"
        | "session.step.started"
        | "permission.replied" => Some(HookActivityState::Working),
        "permissionrequest" | "permission.asked" => Some(HookActivityState::Waiting),
        "notification" => {
            let kind = payload
                .and_then(|v| {
                    v.get("notification_type")
                        .or_else(|| v.get("notificationType"))
                        .and_then(Value::as_str)
                })
                .unwrap_or_default()
                .to_ascii_lowercase();
            if kind == "idle_prompt" {
                Some(HookActivityState::Done)
            } else {
                Some(HookActivityState::Waiting)
            }
        }
        "stop"
        | "agentstop"
        | "subagentstop"
        | "postinvocation"
        | "session.execution.succeeded"
        | "session.execution.interrupted" => Some(HookActivityState::Done),
        "stopfailure" | "erroroccurred" | "error" | "session.execution.failed" => {
            Some(HookActivityState::Error)
        }
        "sessionstart" | "sessionend" => Some(HookActivityState::Idle),
        _ => None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn atomic_write_json_pid<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = PathBuf::from(format!("{}.tmp.{}", path.display(), std::process::id()));
    let data = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_stdin_json() -> Option<Value> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return None;
    }
    let mut raw = String::new();
    if stdin
        .lock()
        .take(MAX_STDIN_BYTES)
        .read_to_string(&mut raw)
        .is_err()
    {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

fn extract_event_name<'a>(parsed: Option<&'a Value>, cli_arg: Option<&'a str>) -> &'a str {
    parsed
        .and_then(|v| {
            v.get("hook_event_name")
                .or_else(|| v.get("hookEventName"))
                .or_else(|| v.get("event"))
                .or_else(|| v.get("eventName"))
                .and_then(Value::as_str)
        })
        .or(cli_arg)
        .unwrap_or("")
        .trim()
}

fn extract_prompt_text(payload: &Value) -> Option<&str> {
    payload
        .get("prompt")
        .or_else(|| payload.get("userPrompt"))
        .or_else(|| payload.get("user_prompt"))
        .or_else(|| payload.get("message"))
        .or_else(|| payload.get("input"))
        .and_then(Value::as_str)
}

pub fn extract_session_id(payload: &Value) -> Option<String> {
    let raw = payload
        .get("session_id")
        .or_else(|| payload.get("sessionId"))
        .or_else(|| payload.get("conversation_id"))
        .or_else(|| payload.get("conversationId"))
        .and_then(Value::as_str)?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 128
        || trimmed.chars().any(|c| c.is_control())
    {
        return None;
    }
    Some(trimmed.to_string())
}

pub fn infer_agent_hint(event_name: &str, payload: Option<&Value>) -> Option<String> {
    if let Some(p) = payload
        && let Some(tp) = p
            .get("transcript_path")
            .or_else(|| p.get("transcriptPath"))
            .and_then(Value::as_str)
    {
        let lower_tp = tp.to_ascii_lowercase();
        if lower_tp.contains(".claude") {
            return Some("claude".to_string());
        }
        if lower_tp.contains(".agents") {
            return Some("agy".to_string());
        }
        if lower_tp.contains(".copilot") {
            return Some("copilot".to_string());
        }
    }
    let lower = event_name.trim().to_ascii_lowercase();
    if lower.starts_with("session.") || lower.starts_with("permission.") {
        return Some("opencode".to_string());
    }
    match lower.as_str() {
        "preinvocation" | "postinvocation" => Some("agy".to_string()),
        "userpromptsubmitted" | "agentstop" | "sessionend" => Some("copilot".to_string()),
        "userpromptsubmit" | "permissionrequest" | "stopfailure" => Some("claude".to_string()),
        _ => None,
    }
}

pub fn summarize_prompt_title(raw: &str) -> Option<String> {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_ascii_lowercase();
    let stripped = if lower.starts_with("use the skill ") {
        collapsed["use the skill ".len()..].trim_start()
    } else {
        collapsed.as_str()
    };
    let trimmed = stripped.trim();
    if trimmed.chars().count() < 3 {
        return None;
    }
    const MAX_CHARS: usize = 48;
    if trimmed.chars().count() <= MAX_CHARS {
        return Some(trimmed.to_string());
    }
    let mut prefix: String = trimmed.chars().take(MAX_CHARS - 1).collect();
    if let Some(last_space) = prefix.rfind(' ')
        && last_space >= MAX_CHARS / 2
    {
        prefix.truncate(last_space);
    }
    Some(format!("{}…", prefix.trim_end()))
}

pub fn run_agent_hook_cli(args: &[String]) -> i32 {
    let Ok(status_file) = std::env::var(ENV_STATUS_FILE) else {
        println!("{{}}");
        return 0;
    };
    let status_file = status_file.trim();
    if status_file.is_empty() {
        println!("{{}}");
        return 0;
    }

    let status_path = Path::new(status_file);
    let parsed = read_stdin_json();
    let event_name = extract_event_name(parsed.as_ref(), args.get(2).map(String::as_str));
    if let Some(state) = map_event_to_state(event_name, parsed.as_ref()) {
        let prev = read_tab_hook_status(status_path);
        let existing_title = prev.as_ref().and_then(|p| p.prompt_title.clone());
        let existing_session_id = prev.as_ref().and_then(|p| p.session_id.clone());
        let existing_agent_hint = prev.as_ref().and_then(|p| p.agent_hint.clone());
        let existing_transcript = prev.as_ref().and_then(|p| p.transcript_path.clone());
        let existing_model = prev.as_ref().and_then(|p| p.model.clone());
        let lower_event = event_name.trim().to_ascii_lowercase();
        let prompt_title = if lower_event == "sessionstart" {
            None
        } else if existing_title.is_some() {
            existing_title
        } else if matches!(
            lower_event.as_str(),
            "userpromptsubmit"
                | "userpromptsubmitted"
                | "preinvocation"
                | "session.execution.started"
        ) {
            parsed
                .as_ref()
                .and_then(extract_prompt_text)
                .and_then(summarize_prompt_title)
        } else {
            None
        };
        let session_id = parsed
            .as_ref()
            .and_then(extract_session_id)
            .or(existing_session_id);
        let agent_hint = infer_agent_hint(event_name, parsed.as_ref()).or(existing_agent_hint);
        let payload = HookStatusPayload {
            state,
            event: event_name.to_string(),
            updated_at_ms: now_ms(),
            prompt_title,
            session_id,
            agent_hint,
            transcript_path: parsed
                .as_ref()
                .and_then(|v| v.get("transcript_path"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or(existing_transcript),
            model: parsed
                .as_ref()
                .and_then(|v| v.get("model"))
                .and_then(|m| m.as_str().or_else(|| m.get("id").and_then(Value::as_str)))
                .map(str::to_string)
                .or(existing_model),
        };
        let _ = atomic_write_json_pid(status_path, &payload);
    }

    println!("{{}}");
    0
}

fn is_velocitty_hook_cmd(cmd: &str) -> bool {
    cmd.to_ascii_lowercase().contains("velocitty") && cmd.contains(HOOK_MARKER)
}

fn entry_has_velocitty_cmd(entry: &Value) -> bool {
    if let Some(cmd) = entry.get("command").and_then(Value::as_str)
        && is_velocitty_hook_cmd(cmd)
    {
        return true;
    }
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter().any(|item| {
                item.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(is_velocitty_hook_cmd)
            })
        })
}

fn load_json_object_or_empty(path: &Path) -> io::Result<Map<String, Value>> {
    match fs::read_to_string(path) {
        Ok(raw) => {
            if raw.trim().is_empty() {
                return Ok(Map::new());
            }
            let val: Value = serde_json::from_str(&raw).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid JSON in {}: {e}", path.display()),
                )
            })?;
            match val {
                Value::Object(map) => Ok(map),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("expected JSON object in {}", path.display()),
                )),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e),
    }
}

pub fn install_claude_hooks_in(settings_path: &Path, bin_path: &str) -> io::Result<()> {
    const EVENTS: &[&str] = &[
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "Notification",
        "Stop",
        "StopFailure",
        "SubagentStop",
        "SessionEnd",
    ];

    let mut root = load_json_object_or_empty(settings_path)?;
    let hooks_val = root
        .entry("hooks".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !hooks_val.is_object() {
        *hooks_val = Value::Object(Map::new());
    }
    let hooks_obj = hooks_val.as_object_mut().expect("hooks is object");

    for event in EVENTS {
        let arr_val = hooks_obj
            .entry((*event).to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if !arr_val.is_array() {
            *arr_val = Value::Array(Vec::new());
        }
        let arr = arr_val.as_array_mut().expect("event hooks is array");
        arr.retain(|entry| !entry_has_velocitty_cmd(entry));
        arr.push(json!({
            "hooks": [{
                "type": "command",
                "command": format!("\"{bin_path}\" {HOOK_MARKER} {event}"),
                "timeout": 5
            }]
        }));
    }

    atomic_write_json_pid(settings_path, &Value::Object(root))
}

pub fn install_agy_hooks_in(hooks_path: &Path, bin_path: &str) -> io::Result<()> {
    let mut root = load_json_object_or_empty(hooks_path)?;

    let flat_hook = |event: &str| {
        json!([{
            "type": "command",
            "command": format!("\"{bin_path}\" {HOOK_MARKER} {event}"),
            "timeout": 5
        }])
    };
    let matcher_hook = |event: &str| {
        json!([{
            "matcher": "*",
            "hooks": [{
                "type": "command",
                "command": format!("\"{bin_path}\" {HOOK_MARKER} {event}"),
                "timeout": 5
            }]
        }])
    };

    root.insert(
        "velocitty-status".to_string(),
        json!({
            "SessionStart": flat_hook("SessionStart"),
            "PreInvocation": flat_hook("PreInvocation"),
            "PostInvocation": flat_hook("PostInvocation"),
            "Stop": flat_hook("Stop"),
            "PreToolUse": matcher_hook("PreToolUse"),
            "PostToolUse": matcher_hook("PostToolUse"),
        }),
    );

    atomic_write_json_pid(hooks_path, &Value::Object(root))
}

pub fn install_copilot_hooks_in(hooks_dir: &Path, bin_path: &str) -> io::Result<()> {
    let hook_entry = |event: &str| {
        json!([{
            "type": "command",
            "command": format!("\"{bin_path}\" {HOOK_MARKER} {event}"),
            "timeoutSec": 5
        }])
    };

    let payload = json!({
        "version": 1,
        "hooks": {
            "sessionStart": hook_entry("sessionStart"),
            "userPromptSubmitted": hook_entry("userPromptSubmitted"),
            "preToolUse": hook_entry("preToolUse"),
            "postToolUse": hook_entry("postToolUse"),
            "agentStop": hook_entry("agentStop"),
            "sessionEnd": hook_entry("sessionEnd"),
        }
    });

    atomic_write_json_pid(&hooks_dir.join("velocitty-status.json"), &payload)
}

const OPENCODE_PLUGIN_JS: &str = include_str!("../data/opencode-plugin/index.js");

pub fn install_opencode_plugin_in(plugin_dir: &Path, bin_path: &str) -> io::Result<()> {
    let bin_literal = serde_json::to_string(bin_path).map_err(io::Error::other)?;
    let js = OPENCODE_PLUGIN_JS.replace("\"__VELOCITTY_BIN__\"", &bin_literal);
    fs::create_dir_all(plugin_dir)?;
    let manifest = json!({
        "name": "velocitty-status",
        "version": env!("CARGO_PKG_VERSION"),
        "type": "module",
        "main": "index.js"
    });
    atomic_write_json_pid(&plugin_dir.join("package.json"), &manifest)?;
    let index = plugin_dir.join("index.js");
    if fs::read_to_string(&index).ok().as_deref() != Some(js.as_str()) {
        fs::write(&index, js)?;
    }
    Ok(())
}

pub fn install_all_agent_hooks_for_current_exe() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe_str = exe.to_string_lossy();
    // Never write to real user config directories from `cargo test` binaries.
    if exe_str.contains("/target/") && exe_str.contains("/deps/") {
        return;
    }

    let home = home_dir();
    let claude_path = home.join(".claude").join("settings.json");
    if let Err(err) = install_claude_hooks_in(&claude_path, &exe_str) {
        eprintln!(
            "velocitty: failed to install Claude hooks at {}: {err}",
            claude_path.display()
        );
    }

    let agy_path = home.join(".agents").join("hooks.json");
    if let Err(err) = install_agy_hooks_in(&agy_path, &exe_str) {
        eprintln!(
            "velocitty: failed to install agy hooks at {}: {err}",
            agy_path.display()
        );
    }

    let copilot_dir = home.join(".copilot").join("hooks");
    if let Err(err) = install_copilot_hooks_in(&copilot_dir, &exe_str) {
        eprintln!(
            "velocitty: failed to install Copilot hooks at {}: {err}",
            copilot_dir.display()
        );
    }

    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let opencode_dir = config_home
        .join("opencode")
        .join("plugins")
        .join("velocitty-status");
    if let Err(err) = install_opencode_plugin_in(&opencode_dir, &exe_str) {
        eprintln!(
            "velocitty: failed to install OpenCode plugin at {}: {err}",
            opencode_dir.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn make_temp_dir(label: &str) -> PathBuf {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "velocitty-hooks-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn maps_claude_agy_and_copilot_events() {
        assert_eq!(
            map_event_to_state("UserPromptSubmit", None),
            Some(HookActivityState::Working)
        );
        assert_eq!(
            map_event_to_state("userPromptSubmitted", None),
            Some(HookActivityState::Working)
        );
        assert_eq!(
            map_event_to_state("PreInvocation", None),
            Some(HookActivityState::Working)
        );
        assert_eq!(
            map_event_to_state("PreToolUse", None),
            Some(HookActivityState::Working)
        );
        assert_eq!(
            map_event_to_state("PostToolUse", None),
            Some(HookActivityState::Working)
        );
        assert_eq!(
            map_event_to_state("PermissionRequest", None),
            Some(HookActivityState::Waiting)
        );
        assert_eq!(
            map_event_to_state(
                "Notification",
                Some(&json!({"notification_type": "permission_prompt"}))
            ),
            Some(HookActivityState::Waiting)
        );
        assert_eq!(
            map_event_to_state(
                "Notification",
                Some(&json!({"notification_type": "idle_prompt"}))
            ),
            Some(HookActivityState::Done)
        );
        assert_eq!(
            map_event_to_state("Stop", None),
            Some(HookActivityState::Done)
        );
        assert_eq!(
            map_event_to_state("agentStop", None),
            Some(HookActivityState::Done)
        );
        assert_eq!(
            map_event_to_state("PostInvocation", None),
            Some(HookActivityState::Done)
        );
        assert_eq!(
            map_event_to_state("StopFailure", None),
            Some(HookActivityState::Error)
        );
        assert_eq!(
            map_event_to_state("errorOccurred", None),
            Some(HookActivityState::Error)
        );
        assert_eq!(
            map_event_to_state("SessionStart", None),
            Some(HookActivityState::Idle)
        );
        assert_eq!(
            map_event_to_state("sessionEnd", None),
            Some(HookActivityState::Idle)
        );
        assert_eq!(map_event_to_state("UnknownEvent", None), None);
    }

    #[test]
    fn install_claude_hooks_preserves_iterm2_and_is_idempotent() {
        let dir = make_temp_dir("claude");
        let path = dir.join("settings.json");
        let initial = json!({
            "apiKeyHelper": "/usr/local/bin/helper",
            "model": "opus",
            "hooks": {
                "Stop": [{
                    "hooks": [{
                        "type": "command",
                        "command": "\"/Users/me/.config/iterm2/it2\" handle-agent-hook"
                    }]
                }],
                "UserPromptSubmit": [{
                    "hooks": [{
                        "type": "command",
                        "command": "\"/Users/me/.config/iterm2/it2\" handle-agent-hook"
                    }]
                }]
            }
        });
        fs::write(&path, serde_json::to_string_pretty(&initial).unwrap()).unwrap();

        install_claude_hooks_in(
            &path,
            "/Applications/Velocitty.app/Contents/MacOS/velocitty",
        )
        .expect("first install");
        install_claude_hooks_in(
            &path,
            "/Applications/Velocitty.app/Contents/MacOS/velocitty",
        )
        .expect("second install");

        let updated: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(updated["apiKeyHelper"], "/usr/local/bin/helper");
        assert_eq!(updated["model"], "opus");

        let stop_hooks = updated["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop_hooks.len(), 2, "must keep it2 + 1 velocitty hook");
        assert!(
            stop_hooks[0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("handle-agent-hook")
        );
        assert!(
            stop_hooks[1]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("velocitty\" agent-hook Stop")
        );
        assert!(updated["hooks"]["SessionStart"].as_array().unwrap().len() == 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_agy_hooks_preserves_other_named_hooks() {
        let dir = make_temp_dir("agy");
        let path = dir.join("hooks.json");
        fs::write(
            &path,
            serde_json::to_string_pretty(&json!({
                "custom-audit": {
                    "Stop": [{ "type": "command", "command": "echo audit" }]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        install_agy_hooks_in(&path, "/opt/velocitty").expect("install agy hooks");
        let parsed: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();

        assert!(parsed.get("custom-audit").is_some());
        let vs = &parsed["velocitty-status"];
        assert!(
            vs["SessionStart"][0]["command"]
                .as_str()
                .unwrap()
                .contains("agent-hook SessionStart")
        );
        assert_eq!(vs["PreToolUse"][0]["matcher"], "*");
        assert!(
            vs["PreToolUse"][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("agent-hook PreToolUse")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn maps_opencode_events_and_hint() {
        for (event, state) in [
            ("session.execution.started", HookActivityState::Working),
            ("permission.asked", HookActivityState::Waiting),
            ("permission.replied", HookActivityState::Working),
            ("session.execution.succeeded", HookActivityState::Done),
            ("session.execution.interrupted", HookActivityState::Done),
            ("session.execution.failed", HookActivityState::Error),
        ] {
            assert_eq!(map_event_to_state(event, None), Some(state), "{event}");
            assert_eq!(infer_agent_hint(event, None).as_deref(), Some("opencode"));
        }
        assert_eq!(infer_agent_hint("SessionStart", None), None);
    }

    #[test]
    fn install_opencode_plugin_embeds_bin_and_is_idempotent() {
        let dir = make_temp_dir("opencode").join("velocitty-status");
        install_opencode_plugin_in(&dir, "/opt/velo \"citty\"").expect("install plugin");
        install_opencode_plugin_in(&dir, "/opt/velo \"citty\"").expect("reinstall plugin");
        let js = fs::read_to_string(dir.join("index.js")).unwrap();
        assert!(js.contains(r#"const BIN = "/opt/velo \"citty\"";"#));
        assert!(!js.contains("__VELOCITTY_BIN__"));
        let manifest: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("package.json")).unwrap()).unwrap();
        assert_eq!(manifest["main"], "index.js");
        assert_eq!(manifest["type"], "module");
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn cleanup_removes_opencode_usage_log() {
        let dir = make_temp_dir("cleanup");
        let status = dir.join("tab-9.json");
        fs::write(&status, "{}").unwrap();
        fs::write(opencode_usage_file(&status), "{}\n").unwrap();
        assert_eq!(
            opencode_usage_file(&status),
            dir.join("tab-9.opencode.jsonl")
        );
        cleanup_tab_hook_status(&status);
        assert!(!status.exists());
        assert!(!opencode_usage_file(&status).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn install_copilot_hooks_writes_v1_schema() {
        let dir = make_temp_dir("copilot");
        install_copilot_hooks_in(&dir, "/opt/velocitty").expect("install copilot hooks");
        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("velocitty-status.json")).unwrap())
                .unwrap();

        assert_eq!(parsed["version"], 1);
        assert!(
            parsed["hooks"]["agentStop"][0]["command"]
                .as_str()
                .unwrap()
                .contains("agent-hook agentStop")
        );
        assert_eq!(parsed["hooks"]["agentStop"][0]["timeoutSec"], 5);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_payload_roundtrip_and_cleanup() {
        let dir = make_temp_dir("status");
        let path = dir.join("tab-42.json");
        let payload = HookStatusPayload {
            state: HookActivityState::Done,
            event: "Stop".to_string(),
            updated_at_ms: 123_456,
            prompt_title: Some("Container SSH host para Podman".to_string()),
            session_id: Some("sess-xyz-123".to_string()),
            agent_hint: Some("claude".to_string()),
            transcript_path: None,
            model: None,
        };
        atomic_write_json_pid(&path, &payload).expect("write status");
        assert_eq!(read_tab_hook_status(&path), Some(payload));
        cleanup_tab_hook_status(&path);
        assert!(!path.exists());

        // Legacy payload without `prompt_title` / `session_id` still deserializes cleanly.
        let legacy: HookStatusPayload =
            serde_json::from_str(r#"{"state":"working","event":"PreToolUse","updated_at_ms":1}"#)
                .expect("legacy payload");
        assert_eq!(legacy.prompt_title, None);
        assert_eq!(legacy.session_id, None);
        assert_eq!(legacy.agent_hint, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hook_payload_extracts_session_id_and_agent_hint() {
        let claude_json = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "550e8400-e29b-41d4-a716-446655440000",
            "transcript_path": "/Users/dev/.claude/projects/foo/550e8400.jsonl"
        });
        assert_eq!(
            extract_session_id(&claude_json).as_deref(),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
        assert_eq!(
            infer_agent_hint("UserPromptSubmit", Some(&claude_json)).as_deref(),
            Some("claude")
        );

        let agy_json = json!({ "conversationId": "conv-99" });
        assert_eq!(extract_session_id(&agy_json).as_deref(), Some("conv-99"));
        assert_eq!(
            infer_agent_hint("PreInvocation", Some(&agy_json)).as_deref(),
            Some("agy")
        );

        let bad_json = json!({ "session_id": "bad\nid" });
        assert_eq!(extract_session_id(&bad_json), None);
    }

    #[test]
    fn summarize_prompt_title_cleans_and_truncates() {
        assert_eq!(
            summarize_prompt_title("  Use the skill log-inspector:   check HTTP 500 errors  "),
            Some("log-inspector: check HTTP 500 errors".to_string())
        );
        assert_eq!(summarize_prompt_title("ok"), None);
        let long = "Investigate persistent connection issue in production ingress cluster gateway";
        let shortened = summarize_prompt_title(long).unwrap();
        assert!(shortened.ends_with('…'));
        assert!(shortened.chars().count() <= 48);
    }
}
