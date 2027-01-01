use crate::focus::FocusConfig;
use crate::state::PetSettings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{App, AppHandle, Manager, PhysicalPosition, WebviewWindow};

const POSITION_FILE_NAME: &str = "window_position.json";
const SETTINGS_FILE_NAME: &str = "settings.json";
const FOCUS_FILE_NAME: &str = "focus.json";
const RECENT_WORKSPACES_FILE_NAME: &str = "recent_workspaces.json";
const STUDIO_CHATS_FILE_NAME: &str = "studio_chats.json";
const AGY_CONVERSATIONS_FILE_NAME: &str = "agy_conversations.json";
const POSTMAN_LINKS_FILE_NAME: &str = "postman_links.json";
const MAX_RECENT_WORKSPACES: usize = 10;
const MAX_STUDIO_CHAT_MESSAGES_PER_WS: usize = 60;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Suppresses the transient console/PowerShell window flash on Windows for background subprocesses.
pub fn hide_console_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Async (`tokio::process::Command`) counterpart of [`hide_console_window`].
pub fn hide_console_window_tokio(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Parses a single `.env` line (`KEY=VALUE`), ignoring comments and blank lines.
pub fn parse_dotenv_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let cleaned = trimmed.strip_prefix("export ").unwrap_or(trimmed);
    let (raw_key, raw_val) = cleaned.split_once('=')?;
    let key = raw_key.trim();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }

    let val = raw_val.trim();
    let unquoted = if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
        || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
    {
        &val[1..val.len() - 1]
    } else {
        val
    };

    Some((key.to_string(), unquoted.to_string()))
}

fn load_dotenv_file(path: &Path) {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return;
    };

    for line in contents.lines() {
        if let Some((key, val)) = parse_dotenv_line(line) {
            // Do not overwrite variables already provided by the shell environment
            if std::env::var_os(&key).is_none() && !val.is_empty() {
                std::env::set_var(key, val);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConfig {
    pub gemini_model: String,
    pub gemini_api_key: String,
    pub openai_api_key: String,
    #[serde(default = "default_openai_url")]
    pub openai_base_url: String,
    pub tts_voice: String,
    #[serde(default)]
    pub workspace_root: String,
    #[serde(default = "default_llm_provider")]
    pub llm_provider: String,
    #[serde(default)]
    pub anthropic_api_key: String,
    #[serde(default = "default_ollama_url")]
    pub ollama_base_url: String,
    #[serde(default)]
    pub llm_model: String,
    #[serde(default)]
    pub commandcode_api_key: String,
    #[serde(default)]
    pub commandcode_bin_path: String,
}

fn default_llm_provider() -> String {
    "gemini".to_string()
}

fn default_ollama_url() -> String {
    "http://localhost:11434".to_string()
}

fn default_openai_url() -> String {
    "https://api.openai.com/v1".to_string()
}

pub fn expand_tilde_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home_str = home.to_string_lossy();
            let rest = trimmed.trim_start_matches('~');
            return format!("{home_str}{rest}");
        }
    }
    trimmed.to_string()
}

pub fn default_workspace_root() -> String {
    std::env::var("DARKDEV_WORKSPACE")
        .ok()
        .map(|v| expand_tilde_path(&v))
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        })
        .unwrap_or_default()
}

pub fn read_ai_config() -> AiConfig {
    let gemini_model = std::env::var("GEMINI_MODEL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "gemini-3.8-flash".to_string());
    let gemini_api_key = std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let openai_api_key = std::env::var("OPENAI_API_KEY")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let openai_base_url = std::env::var("OPENAI_BASE_URL")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(default_openai_url);
    let tts_voice = std::env::var("DARKDEV_TTS_VOICE")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "Damayanti".to_string());
    let workspace_root = default_workspace_root();
    let llm_provider = std::env::var("DARKDEV_LLM_PROVIDER")
        .ok()
        .map(|v| crate::ai::LlmProvider::parse(&v).as_str().to_string())
        .unwrap_or_else(default_llm_provider);
    let anthropic_api_key = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let ollama_base_url = std::env::var("OLLAMA_BASE_URL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(default_ollama_url);
    let llm_model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let commandcode_api_key = std::env::var("COMMAND_CODE_API_KEY")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let commandcode_bin_path = std::env::var("DARKDEV_COMMANDCODE_BIN")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default();

    AiConfig {
        gemini_model,
        gemini_api_key,
        openai_api_key,
        openai_base_url,
        tts_voice,
        workspace_root,
        llm_provider,
        anthropic_api_key,
        ollama_base_url,
        llm_model,
        commandcode_api_key,
        commandcode_bin_path,
    }
}

/// Applies AI config immediately to process env and persists it to `<app_config_dir>/.env`.
pub fn save_ai_config(app: &AppHandle, config: &AiConfig) -> Result<AiConfig, String> {
    let model = if config.gemini_model.trim().is_empty() {
        "gemini-3.8-flash".to_string()
    } else {
        config.gemini_model.trim().to_string()
    };
    let gemini_key = config.gemini_api_key.trim().to_string();
    let openai_key = config.openai_api_key.trim().to_string();
    let openai_base_url = if config.openai_base_url.trim().is_empty() {
        default_openai_url()
    } else {
        config.openai_base_url.trim().trim_end_matches('/').to_string()
    };
    let anthropic_key = config.anthropic_api_key.trim().to_string();
    let tts_voice = if config.tts_voice.trim().is_empty() {
        "Damayanti".to_string()
    } else {
        config.tts_voice.trim().to_string()
    };
    let workspace_root = expand_tilde_path(&config.workspace_root);
    let llm_provider = crate::ai::LlmProvider::parse(&config.llm_provider)
        .as_str()
        .to_string();
    let ollama_base_url = if config.ollama_base_url.trim().is_empty() {
        default_ollama_url()
    } else {
        config.ollama_base_url.trim().trim_end_matches('/').to_string()
    };
    let llm_model = config.llm_model.trim().to_string();
    let commandcode_api_key = config.commandcode_api_key.trim().to_string();
    let commandcode_bin_path = expand_tilde_path(&config.commandcode_bin_path);

    std::env::set_var("GEMINI_MODEL", &model);
    std::env::set_var("DARKDEV_TTS_VOICE", &tts_voice);
    std::env::set_var("DARKDEV_LLM_PROVIDER", &llm_provider);
    std::env::set_var("OLLAMA_BASE_URL", &ollama_base_url);
    std::env::set_var("OPENAI_BASE_URL", &openai_base_url);
    if gemini_key.is_empty() {
        std::env::remove_var("GEMINI_API_KEY");
    } else {
        std::env::set_var("GEMINI_API_KEY", &gemini_key);
    }
    if openai_key.is_empty() {
        std::env::remove_var("OPENAI_API_KEY");
    } else {
        std::env::set_var("OPENAI_API_KEY", &openai_key);
    }
    if anthropic_key.is_empty() {
        std::env::remove_var("ANTHROPIC_API_KEY");
    } else {
        std::env::set_var("ANTHROPIC_API_KEY", &anthropic_key);
    }
    if llm_model.is_empty() {
        std::env::remove_var("DARKDEV_LLM_MODEL");
    } else {
        std::env::set_var("DARKDEV_LLM_MODEL", &llm_model);
    }
    if commandcode_api_key.is_empty() {
        std::env::remove_var("COMMAND_CODE_API_KEY");
    } else {
        std::env::set_var("COMMAND_CODE_API_KEY", &commandcode_api_key);
    }
    if commandcode_bin_path.is_empty() {
        std::env::remove_var("DARKDEV_COMMANDCODE_BIN");
    } else {
        std::env::set_var("DARKDEV_COMMANDCODE_BIN", &commandcode_bin_path);
    }
    if workspace_root.is_empty() {
        std::env::remove_var("DARKDEV_WORKSPACE");
    } else {
        std::env::set_var("DARKDEV_WORKSPACE", &workspace_root);
    }

    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|err| format!("Failed to determine configuration directory: {err}"))?;
    std::fs::create_dir_all(&config_dir)
        .map_err(|err| format!("Failed to create configuration directory: {err}"))?;

    let env_path = config_dir.join(".env");
    let content = format!(
        "# Automatically saved by Darkdev Assistant Settings\nDARKDEV_LLM_PROVIDER={llm_provider}\nDARKDEV_LLM_MODEL={llm_model}\nGEMINI_MODEL={model}\nGEMINI_API_KEY={gemini_key}\nOPENAI_API_KEY={openai_key}\nOPENAI_BASE_URL={openai_base_url}\nANTHROPIC_API_KEY={anthropic_key}\nCOMMAND_CODE_API_KEY={commandcode_api_key}\nDARKDEV_COMMANDCODE_BIN={commandcode_bin_path}\nOLLAMA_BASE_URL={ollama_base_url}\nDARKDEV_TTS_VOICE={tts_voice}\nDARKDEV_WORKSPACE={workspace_root}\n"
    );
    std::fs::write(&env_path, content)
        .map_err(|err| format!("Failed to save configuration file: {err}"))?;

    if !workspace_root.is_empty() {
        let _ = record_recent_workspace(app, &workspace_root);
    }

    Ok(AiConfig {
        gemini_model: model,
        gemini_api_key: gemini_key,
        openai_api_key: openai_key,
        openai_base_url,
        tts_voice,
        workspace_root,
        llm_provider,
        anthropic_api_key: anthropic_key,
        ollama_base_url,
        llm_model,
        commandcode_api_key,
        commandcode_bin_path,
    })
}

/// Loads `.env` from app config directory (UI settings, highest priority) and project root (dev).
pub fn load_dotenv(app: Option<&AppHandle>) {
    if let Some(handle) = app {
        if let Ok(config_dir) = handle.path().app_config_dir() {
            // UI-saved settings override project `.env` values when present
            let ui_env = config_dir.join(".env");
            if let Ok(contents) = std::fs::read_to_string(ui_env) {
                for line in contents.lines() {
                    if let Some((key, val)) = parse_dotenv_line(line) {
                        if !val.is_empty() {
                            std::env::set_var(key, val);
                        }
                    }
                }
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        load_dotenv_file(&cwd.join(".env"));
        if let Some(parent) = cwd.parent() {
            load_dotenv_file(&parent.join(".env"));
        }
    }
}

fn settings_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(SETTINGS_FILE_NAME))
}

/// Loads persisted pet settings (autonomous movement, silent mode) if present.
pub fn load_persisted_settings(app: &AppHandle) -> Option<PetSettings> {
    let path = settings_file_path(app)?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<PetSettings>(&raw).ok()
}

/// Persists pet settings to `<app_config_dir>/settings.json`.
pub fn save_persisted_settings(app: &AppHandle, settings: &PetSettings) -> Result<(), String> {
    let path = settings_file_path(app)
        .ok_or_else(|| "Failed to determine configuration directory".to_string())?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }

    let json = serde_json::to_string_pretty(&settings)
        .map_err(|err| format!("Failed to serialize settings: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("Failed to save settings: {err}"))
}

fn recent_workspaces_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(RECENT_WORKSPACES_FILE_NAME))
}

pub fn load_recent_workspaces(app: &AppHandle) -> Vec<String> {
    let mut list = recent_workspaces_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default();

    let current = default_workspace_root();
    if !current.is_empty() && !list.iter().any(|item| item == &current) {
        list.insert(0, current);
        list.truncate(MAX_RECENT_WORKSPACES);
    }
    list
}

pub fn record_recent_workspace(app: &AppHandle, workspace_path: &str) -> Result<Vec<String>, String> {
    let trimmed = workspace_path.trim().to_string();
    if trimmed.is_empty() {
        return Ok(load_recent_workspaces(app));
    }
    let path = recent_workspaces_path(app)
        .ok_or_else(|| "Failed to determine configuration directory".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }

    let mut list = load_recent_workspaces(app);
    list.retain(|item| item != &trimmed);
    list.insert(0, trimmed);
    list.truncate(MAX_RECENT_WORKSPACES);

    let json = serde_json::to_string_pretty(&list)
        .map_err(|err| format!("Failed to serialize recent workspaces: {err}"))?;
    std::fs::write(path, json)
        .map_err(|err| format!("Failed to save recent workspaces: {err}"))?;
    Ok(list)
}

pub fn remove_recent_workspace(app: &AppHandle, workspace_path: &str) -> Result<Vec<String>, String> {
    let target = normalize_workspace_key(workspace_path);
    let path = recent_workspaces_path(app)
        .ok_or_else(|| "Failed to determine configuration directory".to_string())?;
    let mut list: Vec<String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default();
    list.retain(|item| normalize_workspace_key(item) != target);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(&list)
        .map_err(|err| format!("Failed to serialize recent workspaces: {err}"))?;
    std::fs::write(path, json)
        .map_err(|err| format!("Failed to save recent workspaces: {err}"))?;
    Ok(list)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioChatMessage {
    pub role: String,
    pub text: String,
    pub timestamp: String,
}

fn studio_chats_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(STUDIO_CHATS_FILE_NAME))
}

fn load_all_studio_chats(app: &AppHandle) -> std::collections::HashMap<String, Vec<StudioChatMessage>> {
    studio_chats_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_all_studio_chats(
    app: &AppHandle,
    map: &std::collections::HashMap<String, Vec<StudioChatMessage>>,
) -> Result<(), String> {
    let path = studio_chats_path(app)
        .ok_or_else(|| "Failed to determine configuration directory".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(map)
        .map_err(|err| format!("Failed to serialize chat history: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("Failed to save chat history: {err}"))
}

pub fn normalize_workspace_key(workspace_root: &str) -> String {
    let trimmed = workspace_root.trim();
    if trimmed.len() > 1 {
        trimmed.trim_end_matches(['/', '\\']).to_string()
    } else {
        trimmed.to_string()
    }
}

fn postman_links_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(POSTMAN_LINKS_FILE_NAME))
}

fn load_all_postman_links(app: &AppHandle) -> std::collections::HashMap<String, String> {
    postman_links_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_all_postman_links(
    app: &AppHandle,
    map: &std::collections::HashMap<String, String>,
) -> Result<(), String> {
    let path = postman_links_path(app)
        .ok_or_else(|| "Failed to determine configuration directory".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(map)
        .map_err(|err| format!("Failed to serialize Postman links: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("Failed to save Postman links: {err}"))
}

pub fn load_postman_folder(app: &AppHandle, workspace_root: &str) -> Option<String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return None;
    }
    load_all_postman_links(app)
        .remove(&key)
        .map(|v| normalize_workspace_key(&v))
        .filter(|v| !v.is_empty())
}

pub fn save_postman_folder(
    app: &AppHandle,
    workspace_root: &str,
    folder_path: &str,
) -> Result<(), String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return Err("Active workspace is not valid.".to_string());
    }
    let normalized_folder = normalize_workspace_key(folder_path);
    if normalized_folder.is_empty() {
        return Err("Postman folder path cannot be empty.".to_string());
    }
    let mut map = load_all_postman_links(app);
    map.insert(key, normalized_folder);
    save_all_postman_links(app, &map)
}

pub fn remove_postman_folder(app: &AppHandle, workspace_root: &str) -> Result<(), String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return Ok(());
    }
    let mut map = load_all_postman_links(app);
    if map.remove(&key).is_some() {
        save_all_postman_links(app, &map)?;
    }
    Ok(())
}

pub fn load_studio_chat_history(app: &AppHandle, workspace_root: &str) -> Vec<StudioChatMessage> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return Vec::new();
    }
    load_all_studio_chats(app).remove(&key).unwrap_or_default()
}

pub fn append_studio_chat_exchange(
    app: &AppHandle,
    workspace_root: &str,
    user_text: &str,
    assistant_text: &str,
) -> Result<(), String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return Ok(());
    }
    let mut map = load_all_studio_chats(app);
    let list = map.entry(key).or_default();
    let ts = chrono::Local::now().format("%H:%M").to_string();
    list.push(StudioChatMessage {
        role: "user".to_string(),
        text: user_text.to_string(),
        timestamp: ts.clone(),
    });
    list.push(StudioChatMessage {
        role: "assistant".to_string(),
        text: assistant_text.to_string(),
        timestamp: ts,
    });
    if list.len() > MAX_STUDIO_CHAT_MESSAGES_PER_WS {
        let excess = list.len() - MAX_STUDIO_CHAT_MESSAGES_PER_WS;
        list.drain(..excess);
    }
    save_all_studio_chats(app, &map)
}

pub fn clear_studio_chat_history(app: &AppHandle, workspace_root: &str) -> Result<(), String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return Ok(());
    }
    let mut map = load_all_studio_chats(app);
    map.remove(&key);
    let _ = clear_agy_conversation(app, &key);
    save_all_studio_chats(app, &map)
}

fn agy_conversations_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(AGY_CONVERSATIONS_FILE_NAME))
}

fn load_all_agy_conversations(app: &AppHandle) -> std::collections::HashMap<String, String> {
    agy_conversations_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn load_agy_conversation(app: &AppHandle, workspace_root: &str) -> Option<String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return None;
    }
    load_all_agy_conversations(app)
        .remove(&key)
        .filter(|id| !id.trim().is_empty())
}

pub fn save_agy_conversation(
    app: &AppHandle,
    workspace_root: &str,
    conversation_id: &str,
) -> Result<(), String> {
    let key = normalize_workspace_key(workspace_root);
    let cid = conversation_id.trim();
    if key.is_empty() || cid.is_empty() {
        return Ok(());
    }
    let path = agy_conversations_path(app)
        .ok_or_else(|| "Failed to determine configuration directory".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }
    let mut map = load_all_agy_conversations(app);
    map.insert(key, cid.to_string());
    let json = serde_json::to_string_pretty(&map)
        .map_err(|err| format!("Failed to serialize agy conversations: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("Failed to save agy conversations: {err}"))
}

pub fn clear_agy_conversation(app: &AppHandle, workspace_root: &str) -> Result<(), String> {
    let key = normalize_workspace_key(workspace_root);
    if key.is_empty() {
        return Ok(());
    }
    let Some(path) = agy_conversations_path(app) else {
        return Ok(());
    };
    let mut map = load_all_agy_conversations(app);
    if map.remove(&key).is_some() {
        if let Ok(json) = serde_json::to_string_pretty(&map) {
            let _ = std::fs::write(path, json);
        }
    }
    Ok(())
}

fn focus_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(FOCUS_FILE_NAME))
}

/// Loads persisted focus/schedule settings if present.
pub fn load_focus_config(app: &AppHandle) -> Option<FocusConfig> {
    let path = focus_file_path(app)?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<FocusConfig>(&raw).ok()
}

/// Persists focus/schedule settings to `<app_config_dir>/focus.json`.
pub fn save_focus_config(app: &AppHandle, config: &FocusConfig) -> Result<(), String> {
    let path =
        focus_file_path(app).ok_or_else(|| "Failed to determine configuration directory".to_string())?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create configuration directory: {err}"))?;
    }

    let json = serde_json::to_string_pretty(config)
        .map_err(|err| format!("Failed to serialize focus config: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("Failed to save focus config: {err}"))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SavedWindowPosition {
    pub x: i32,
    pub y: i32,
}

fn position_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(POSITION_FILE_NAME))
}

/// Persists the window's current physical position to the app config directory.
pub fn save_window_position(app: &AppHandle, window: &WebviewWindow) {
    let (Some(path), Ok(pos)) = (position_file_path(app), window.outer_position()) else {
        return;
    };

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    if let Ok(json) = serde_json::to_string(&SavedWindowPosition { x: pos.x, y: pos.y }) {
        let _ = std::fs::write(path, json);
    }
}

/// Restores the last saved window position if present, clamping within the active monitor work area.
/// Returns `true` when a saved position was applied.
pub fn restore_window_position(app: &AppHandle, window: &WebviewWindow) -> bool {
    let Some(path) = position_file_path(app) else {
        return false;
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(saved) = serde_json::from_str::<SavedWindowPosition>(&raw) else {
        return false;
    };

    let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) else {
        return window
            .set_position(PhysicalPosition::new(saved.x, saved.y))
            .is_ok();
    };

    let work_area = monitor.work_area();
    let min_x = work_area.position.x;
    let min_y = work_area.position.y;
    let max_x = (work_area.position.x + work_area.size.width as i32 - size.width as i32).max(min_x);
    let max_y =
        (work_area.position.y + work_area.size.height as i32 - size.height as i32).max(min_y);

    let clamped_x = saved.x.clamp(min_x, max_x);
    let clamped_y = saved.y.clamp(min_y, max_y);
    window
        .set_position(PhysicalPosition::new(clamped_x, clamped_y))
        .is_ok()
}

/// Centers the pet window on the primary monitor (screen 1), matching macOS behavior on Linux.
pub fn center_on_primary_monitor(window: &WebviewWindow) -> bool {
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return window.center().is_ok();
    };
    let Ok(size) = window.outer_size() else {
        return window.center().is_ok();
    };

    let work_area = monitor.work_area();
    let x = work_area.position.x + (work_area.size.width as i32 - size.width as i32) / 2;
    let y = work_area.position.y + (work_area.size.height as i32 - size.height as i32) / 2;
    window.set_position(PhysicalPosition::new(x, y)).is_ok()
}

/// Applies OS-specific window and app optimizations per `docs/CODING_RULES.md`.
pub fn configure_app_and_window(app: &mut App, window: &WebviewWindow) {
    let _ = window.set_always_on_top(true);
    let _ = window.set_shadow(false);
    let _ = window.set_skip_taskbar(true);
    let _ = window.set_visible_on_all_workspaces(true);

    // First launch (or reset) always starts on the primary monitor, like macOS.
    if !restore_window_position(app.handle(), window) {
        center_on_primary_monitor(window);
    }

    #[cfg(target_os = "macos")]
    configure_macos(app, window);

    #[cfg(target_os = "windows")]
    configure_windows(app, window);

    if std::env::var("XDG_SESSION_TYPE")
        .map(|session| session.eq_ignore_ascii_case("wayland"))
        .unwrap_or(false)
    {
        eprintln!(
            "Warning: Wayland session detected. Absolute window placement and global shortcuts are restricted by the compositor; use an X11 session for full desktop-pet behavior."
        );
    }
}

#[cfg(target_os = "macos")]
fn configure_macos(app: &mut App, window: &WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};

    // Run as an Accessory app (System Tray + floating pet, no Dock icon clutter)
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    // Configure AppKit NSWindow collection behavior & floating level so Darkdev
    // stays visible above macOS Fullscreen apps and across Spaces.
    if let Ok(ns_win_ptr) = window.ns_window() {
        if !ns_win_ptr.is_null() {
            // SAFETY: Tauri guarantees `ns_window()` returns a valid `NSWindow` pointer
            // on the main thread during `setup`.
            let ns_window = unsafe { &*(ns_win_ptr as *const NSWindow) };
            let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle;
            ns_window.setCollectionBehavior(behavior);
            // NSStatusWindowLevel (25) floats above normal & fullscreen app windows
            ns_window.setLevel(25);
        }
    }
}

#[cfg(target_os = "windows")]
fn configure_windows(_app: &mut App, window: &WebviewWindow) {
    // Ensure Taskbar icon stays hidden on Windows (System Tray only)
    let _ = window.set_skip_taskbar(true);
    // Explicitly set fully transparent backing color on WebView2 (fixes Win11 black-screen surface)
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    let _ = window.set_decorations(false);
    let _ = window.show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dotenv_lines_cleanly() {
        assert_eq!(parse_dotenv_line("# comment"), None);
        assert_eq!(parse_dotenv_line("   "), None);
        assert_eq!(
            parse_dotenv_line("DARKDEV_PORT=49152"),
            Some(("DARKDEV_PORT".to_string(), "49152".to_string()))
        );
        assert_eq!(
            parse_dotenv_line("export DARKDEV_TTS_VOICE=\"Damayanti\""),
            Some(("DARKDEV_TTS_VOICE".to_string(), "Damayanti".to_string()))
        );
        assert_eq!(
            parse_dotenv_line("GEMINI_API_KEY='abc123'"),
            Some(("GEMINI_API_KEY".to_string(), "abc123".to_string()))
        );
        assert_eq!(
            normalize_workspace_key("/Users/dev/project/"),
            "/Users/dev/project"
        );
        assert_eq!(normalize_workspace_key("/"), "/");
    }
}
