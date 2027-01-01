use crate::agent::resolve_workspace_path;
use crate::platform::hide_console_window;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const DB_CONFIG_REL_PATH: &str = ".darkdev/databases.json";
const DB_IGNORED_REL_PATH: &str = ".darkdev/databases.ignored.json";
const MAX_CONNECTIONS: usize = 50;
const MAX_RESULT_ROWS: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DbConnection {
    pub id: String,
    pub name: String,
    pub engine: String, // "sqlite" | "postgres" | "mysql" | "redis"
    pub target: String, // legacy: file path for sqlite, URL for postgres/mysql/redis
    #[serde(default = "default_source")]
    pub source: String, // "workspace" | "discovered"
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbConnectionInput {
    pub id: Option<String>,
    pub name: String,
    pub engine: String,
    pub target: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub database: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedUrl {
    host: String,
    port: Option<u16>,
    username: String,
    password: String,
    database: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DbQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub raw_output: String,
    pub row_count: usize,
    pub elapsed_ms: u64,
}

fn default_source() -> String {
    "workspace".to_string()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((high << 4) | low);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_connection_url(raw: &str) -> Option<ParsedUrl> {
    let rest = raw.trim().split_once("://")?.1;
    if rest.is_empty() {
        return None;
    }
    let (authority, db_part) = match rest.split_once('/') {
        Some((authority, db)) => (authority, db),
        None => (rest, ""),
    };
    let database = db_part
        .split('?')
        .next()
        .unwrap_or("")
        .trim_matches('/')
        .to_string();
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, hostport)) => (Some(userinfo), hostport),
        None => (None, authority),
    };
    let (username, password) = match userinfo {
        Some(info) => match info.split_once(':') {
            Some((user, pass)) => (percent_decode(user), percent_decode(pass)),
            None => (percent_decode(info), String::new()),
        },
        None => (String::new(), String::new()),
    };
    let (host, port_str) = if hostport.starts_with('[') {
        match hostport.rfind("]:") {
            Some(idx) => (
                hostport[1..idx].to_string(),
                Some(hostport[idx + 2..].to_string()),
            ),
            None => (
                hostport.trim_matches(|c| c == '[' || c == ']').to_string(),
                None,
            ),
        }
    } else {
        match hostport.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port.to_string())),
            None => (hostport.to_string(), None),
        }
    };
    Some(ParsedUrl {
        host,
        port: port_str.and_then(|p| p.parse::<u16>().ok()),
        username,
        password,
        database,
    })
}

fn resolved_server_parts(conn: &DbConnection) -> Option<ParsedUrl> {
    if !conn.host.trim().is_empty() {
        return Some(ParsedUrl {
            host: conn.host.trim().to_string(),
            port: conn.port,
            username: conn.username.trim().to_string(),
            password: conn.password.clone(),
            database: conn.database.trim().to_string(),
        });
    }
    let target = conn.target.trim();
    if target.contains("://") {
        return parse_connection_url(target);
    }
    None
}

pub fn normalize_engine(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" | "pg" => "postgres",
        "mysql" | "mariadb" => "mysql",
        "redis" => "redis",
        _ => "sqlite",
    }
}

fn load_saved_connections(workspace: &Path) -> Vec<DbConnection> {
    let path = workspace.join(DB_CONFIG_REL_PATH);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut list: Vec<DbConnection> = serde_json::from_str(&raw).unwrap_or_default();
    for conn in &mut list {
        conn.engine = normalize_engine(&conn.engine).to_string();
        conn.source = "workspace".to_string();
    }
    list
}

fn save_connections(workspace: &Path, list: &[DbConnection]) -> Result<(), String> {
    let path = workspace.join(DB_CONFIG_REL_PATH);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create .darkdev directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(list)
        .map_err(|err| format!("Failed to serialize database connections: {err}"))?;
    fs::write(&path, json).map_err(|err| format!("Failed to write {}: {err}", path.display()))
}

fn load_ignored_discovered(workspace: &Path) -> Vec<String> {
    let path = workspace.join(DB_IGNORED_REL_PATH);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn save_ignored_discovered(workspace: &Path, list: &[String]) -> Result<(), String> {
    let path = workspace.join(DB_IGNORED_REL_PATH);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create .darkdev directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(list)
        .map_err(|err| format!("Failed to serialize ignored connections: {err}"))?;
    fs::write(&path, json).map_err(|err| format!("Failed to write {}: {err}", path.display()))
}

fn scan_sqlite_files(workspace: &Path, dir: &Path, depth: usize, out: &mut Vec<DbConnection>) {
    if depth > 5 || out.len() >= 30 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if name.starts_with('.') || name == "node_modules" || name == "target" || name == "dist"
            {
                continue;
            }
            scan_sqlite_files(workspace, &path, depth + 1, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if matches!(
                ext.to_ascii_lowercase().as_str(),
                "sqlite" | "sqlite3" | "db"
            ) {
                if let Ok(rel) = path.strip_prefix(workspace) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    out.push(DbConnection {
                        id: format!("sqlite-auto-{rel_str}"),
                        name,
                        engine: "sqlite".to_string(),
                        target: rel_str,
                        source: "discovered".to_string(),
                        host: String::new(),
                        port: None,
                        database: String::new(),
                        username: String::new(),
                        password: String::new(),
                    });
                }
            }
        }
    }
}

pub fn list_connections(workspace: &Path) -> Vec<DbConnection> {
    let mut out = load_saved_connections(workspace);
    let ignored = load_ignored_discovered(workspace);
    let mut discovered = Vec::new();
    scan_sqlite_files(workspace, workspace, 0, &mut discovered);
    for item in discovered {
        if ignored.iter().any(|t| t == &item.target) {
            continue;
        }
        if !out
            .iter()
            .any(|c| c.engine == "sqlite" && c.target == item.target)
        {
            out.push(item);
        }
    }
    out
}

pub fn save_connection(
    workspace: &Path,
    input: DbConnectionInput,
) -> Result<Vec<DbConnection>, String> {
    let name = input.name.trim().to_string();
    let target = input.target.trim().to_string();
    let engine = normalize_engine(&input.engine).to_string();
    let mut host = input.host.as_deref().unwrap_or("").trim().to_string();
    let mut port = input.port;
    let mut database = input.database.as_deref().unwrap_or("").trim().to_string();
    let mut username = input.username.as_deref().unwrap_or("").trim().to_string();
    let mut password = input.password.unwrap_or_default();

    if name.is_empty() {
        return Err("Connection name is required.".to_string());
    }
    if engine == "sqlite" {
        if target.is_empty() {
            return Err("SQLite database file path is required.".to_string());
        }
        host.clear();
        port = None;
        database.clear();
        username.clear();
        password.clear();
    } else if host.is_empty() && target.is_empty() {
        return Err(format!(
            "Host is required for {} connections.",
            engine.to_uppercase()
        ));
    }

    let mut saved = load_saved_connections(workspace);
    if let Some(existing_id) = input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(conn) = saved.iter_mut().find(|c| c.id == existing_id) {
            conn.name = name;
            conn.engine = engine;
            conn.target = target;
            conn.host = host;
            conn.port = port;
            conn.database = database;
            conn.username = username;
            conn.password = password;
            save_connections(workspace, &saved)?;
            return Ok(list_connections(workspace));
        }
    }

    if saved.len() >= MAX_CONNECTIONS {
        return Err(format!(
            "Database connection limit reached ({MAX_CONNECTIONS})."
        ));
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    saved.insert(
        0,
        DbConnection {
            id: format!("db-{:x}", nanos),
            name,
            engine,
            target,
            source: "workspace".to_string(),
            host,
            port,
            database,
            username,
            password,
        },
    );
    save_connections(workspace, &saved)?;
    Ok(list_connections(workspace))
}

pub fn delete_connection(workspace: &Path, id: &str) -> Result<Vec<DbConnection>, String> {
    let mut saved = load_saved_connections(workspace);
    let before = saved.len();
    saved.retain(|c| c.id != id);
    if saved.len() != before {
        save_connections(workspace, &saved)?;
        return Ok(list_connections(workspace));
    }

    let mut discovered = Vec::new();
    scan_sqlite_files(workspace, workspace, 0, &mut discovered);
    if let Some(found) = discovered.into_iter().find(|c| c.id == id) {
        let mut ignored = load_ignored_discovered(workspace);
        if !ignored.contains(&found.target) {
            ignored.push(found.target);
            save_ignored_discovered(workspace, &ignored)?;
        }
    }
    Ok(list_connections(workspace))
}

pub fn parse_sqlite_json_result(raw: &str, elapsed_ms: u64) -> DbQueryResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DbQueryResult {
            columns: Vec::new(),
            rows: Vec::new(),
            raw_output: "Query executed successfully (0 rows).".to_string(),
            row_count: 0,
            elapsed_ms,
        };
    }

    if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<String>> = Vec::new();

        for item in items.into_iter().take(MAX_RESULT_ROWS) {
            if let serde_json::Value::Object(map) = item {
                if columns.is_empty() {
                    columns = map.keys().cloned().collect();
                }
                let row = columns
                    .iter()
                    .map(|col| match map.get(col) {
                        None | Some(serde_json::Value::Null) => "NULL".to_string(),
                        Some(serde_json::Value::String(s)) => s.clone(),
                        Some(other) => other.to_string(),
                    })
                    .collect();
                rows.push(row);
            }
        }

        let row_count = rows.len();
        return DbQueryResult {
            columns,
            rows,
            raw_output: trimmed.to_string(),
            row_count,
            elapsed_ms,
        };
    }

    DbQueryResult {
        columns: vec!["Result".to_string()],
        rows: trimmed
            .lines()
            .take(MAX_RESULT_ROWS)
            .map(|l| vec![l.to_string()])
            .collect(),
        raw_output: trimmed.to_string(),
        row_count: trimmed.lines().count().min(MAX_RESULT_ROWS),
        elapsed_ms,
    }
}

pub fn parse_tsv_table_result(raw: &str, elapsed_ms: u64) -> DbQueryResult {
    let lines: Vec<&str> = raw
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return DbQueryResult {
            columns: Vec::new(),
            rows: Vec::new(),
            raw_output: "Query executed successfully (0 rows).".to_string(),
            row_count: 0,
            elapsed_ms,
        };
    }

    let columns: Vec<String> = lines[0].split('\t').map(|s| s.to_string()).collect();
    let rows: Vec<Vec<String>> = lines
        .iter()
        .skip(1)
        .take(MAX_RESULT_ROWS)
        .map(|line| line.split('\t').map(|s| s.to_string()).collect())
        .collect();
    let row_count = rows.len();

    DbQueryResult {
        columns,
        rows,
        raw_output: raw.trim().to_string(),
        row_count,
        elapsed_ms,
    }
}

pub fn parse_redis_lines_result(raw: &str, elapsed_ms: u64) -> DbQueryResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DbQueryResult {
            columns: vec!["Response".to_string()],
            rows: vec![vec!["(nil)".to_string()]],
            raw_output: "(nil)".to_string(),
            row_count: 0,
            elapsed_ms,
        };
    }
    let rows: Vec<Vec<String>> = trimmed
        .lines()
        .take(MAX_RESULT_ROWS)
        .map(|l| vec![l.to_string()])
        .collect();
    let row_count = rows.len();
    DbQueryResult {
        columns: vec!["Value".to_string()],
        rows,
        raw_output: trimmed.to_string(),
        row_count,
        elapsed_ms,
    }
}

fn resolve_sqlite_target(workspace: &Path, target: &str) -> Result<String, String> {
    let trimmed = target.trim();
    let p = Path::new(trimmed);
    if p.is_absolute() {
        return Ok(trimmed.to_string());
    }
    let resolved = resolve_workspace_path(workspace, trimmed)?;
    Ok(resolved.to_string_lossy().to_string())
}

fn db_cli_env_override(bin_name: &str) -> Option<String> {
    let key = match bin_name {
        "psql" => "DARKDEV_PSQL_BIN",
        "mysql" => "DARKDEV_MYSQL_BIN",
        "redis-cli" => "DARKDEV_REDIS_CLI_BIN",
        "sqlite3" => "DARKDEV_SQLITE3_BIN",
        _ => return None,
    };
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn keg_prefix_matches(bin_name: &str, formula: &str) -> bool {
    match bin_name {
        "psql" => formula.starts_with("postgresql") || formula.starts_with("libpq"),
        "mysql" => formula.starts_with("mysql") || formula.starts_with("mariadb"),
        "redis-cli" => formula.starts_with("redis"),
        _ => false,
    }
}

/// Resolves DB CLI binaries beyond the inherited GUI PATH (Homebrew, Postgres.app, keg-only
/// formula bins, and Windows installer locations).
fn resolve_db_cli_bin(bin_name: &str) -> String {
    if let Some(custom) = db_cli_env_override(bin_name) {
        return custom;
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(unix)]
    {
        for dir in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/opt/local/bin",
        ] {
            candidates.push(PathBuf::from(dir).join(bin_name));
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            candidates.push(home.join(".local/bin").join(bin_name));
            candidates.push(home.join("bin").join(bin_name));
            if bin_name == "psql" {
                candidates
                    .push(home.join("Applications/Postgres.app/Contents/Versions/latest/bin/psql"));
            }
        }
        if bin_name == "psql" {
            candidates.push(PathBuf::from(
                "/Applications/Postgres.app/Contents/Versions/latest/bin/psql",
            ));
            let versions_root = PathBuf::from("/Applications/Postgres.app/Contents/Versions");
            if let Ok(entries) = std::fs::read_dir(&versions_root) {
                for entry in entries.flatten() {
                    candidates.push(entry.path().join("bin").join("psql"));
                }
            }
        }
        for opt_root in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let Ok(entries) = std::fs::read_dir(opt_root) else {
                continue;
            };
            for entry in entries.flatten() {
                let formula = entry.file_name().to_string_lossy().to_string();
                if keg_prefix_matches(bin_name, &formula) {
                    let candidate = entry.path().join("bin").join(bin_name);
                    if candidate.is_file() {
                        candidates.push(candidate);
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for base in ["C:\\Program Files", "C:\\Program Files (x86)"] {
            let root = PathBuf::from(base);
            if bin_name == "psql" {
                if let Ok(entries) = std::fs::read_dir(root.join("PostgreSQL")) {
                    for entry in entries.flatten() {
                        dirs.push(entry.path().join("bin"));
                    }
                }
            } else if bin_name == "mysql" {
                if let Ok(entries) = std::fs::read_dir(root.join("MySQL")) {
                    for entry in entries.flatten() {
                        dirs.push(entry.path().join("bin"));
                    }
                }
            } else if bin_name == "redis-cli" {
                dirs.push(root.join("Redis"));
            }
        }
        for dir in dirs {
            candidates.push(dir.join(format!("{bin_name}.exe")));
        }
    }
    for candidate in candidates {
        if candidate.is_file() {
            return candidate.to_string_lossy().to_string();
        }
    }
    bin_name.to_string()
}

pub fn run_query(
    workspace: &Path,
    conn: &DbConnection,
    query: &str,
) -> Result<DbQueryResult, String> {
    let clean_query = query.trim();
    if clean_query.is_empty() {
        return Err("Query cannot be empty.".to_string());
    }
    let start = Instant::now();
    let engine = normalize_engine(&conn.engine);

    match engine {
        "sqlite" => {
            let db_path = resolve_sqlite_target(workspace, &conn.target)?;
            let mut cmd = Command::new(resolve_db_cli_bin("sqlite3"));
            cmd.args(["-json", &db_path, clean_query]);
            let out = hide_console_window(&mut cmd)
                .output()
                .map_err(|err| format!("sqlite3 CLI not found or failed: {err}"))?;
            let elapsed = start.elapsed().as_millis() as u64;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    "sqlite3 query failed.".to_string()
                } else {
                    stderr
                });
            }
            Ok(parse_sqlite_json_result(
                &String::from_utf8_lossy(&out.stdout),
                elapsed,
            ))
        }
        "postgres" => {
            let mut cmd = Command::new(resolve_db_cli_bin("psql"));
            if let Some(parts) = resolved_server_parts(conn) {
                if !parts.host.is_empty() {
                    cmd.arg("-h").arg(&parts.host);
                }
                if let Some(port) = parts.port {
                    cmd.arg("-p").arg(port.to_string());
                }
                if !parts.username.is_empty() {
                    cmd.arg("-U").arg(&parts.username);
                }
                if !parts.database.is_empty() {
                    cmd.arg("-d").arg(&parts.database);
                }
                if !parts.password.is_empty() {
                    cmd.env("PGPASSWORD", &parts.password);
                }
            } else {
                cmd.arg(conn.target.trim());
            }
            cmd.args(["-A", "-F", "\t", "-P", "footer=off", "-c", clean_query]);
            let out = hide_console_window(&mut cmd)
                .output()
                .map_err(|err| format!("psql CLI not found or failed: {err}"))?;
            let elapsed = start.elapsed().as_millis() as u64;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    "psql query failed.".to_string()
                } else {
                    stderr
                });
            }
            Ok(parse_tsv_table_result(
                &String::from_utf8_lossy(&out.stdout),
                elapsed,
            ))
        }
        "mysql" => {
            let mut cmd = Command::new(resolve_db_cli_bin("mysql"));
            if let Some(parts) = resolved_server_parts(conn) {
                if !parts.host.is_empty() {
                    cmd.arg("-h").arg(&parts.host);
                }
                if let Some(port) = parts.port {
                    cmd.arg("-P").arg(port.to_string());
                }
                if !parts.username.is_empty() {
                    cmd.arg("-u").arg(&parts.username);
                }
                if !parts.database.is_empty() {
                    cmd.arg("-D").arg(&parts.database);
                }
                if !parts.password.is_empty() {
                    cmd.env("MYSQL_PWD", &parts.password);
                }
            } else {
                let target = conn.target.trim();
                if !target.is_empty() {
                    cmd.arg(target);
                }
            }
            cmd.args(["-B", "-e", clean_query]);
            let out = hide_console_window(&mut cmd)
                .output()
                .map_err(|err| format!("mysql CLI not found or failed: {err}"))?;
            let elapsed = start.elapsed().as_millis() as u64;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    "mysql query failed.".to_string()
                } else {
                    stderr
                });
            }
            Ok(parse_tsv_table_result(
                &String::from_utf8_lossy(&out.stdout),
                elapsed,
            ))
        }
        "redis" => {
            let args: Vec<&str> = clean_query.split_whitespace().collect();
            let mut cmd = Command::new(resolve_db_cli_bin("redis-cli"));
            cmd.arg("--raw");
            if let Some(parts) = resolved_server_parts(conn) {
                if !parts.host.is_empty() {
                    cmd.arg("-h").arg(&parts.host);
                }
                if let Some(port) = parts.port {
                    cmd.arg("-p").arg(port.to_string());
                }
                if !parts.password.is_empty() {
                    cmd.env("REDISCLI_AUTH", &parts.password);
                }
                if !parts.database.is_empty() {
                    cmd.arg("-n").arg(&parts.database);
                }
            } else {
                let target = conn.target.trim();
                if target.contains("://") {
                    cmd.arg("-u").arg(target);
                } else if let Some((host, port)) = target.rsplit_once(':') {
                    cmd.arg("-h").arg(host);
                    if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
                        cmd.arg("-p").arg(port);
                    }
                } else if !target.is_empty() {
                    cmd.arg("-h").arg(target);
                }
            }
            cmd.args(&args);
            let out = hide_console_window(&mut cmd)
                .output()
                .map_err(|err| format!("redis-cli not found or failed: {err}"))?;
            let elapsed = start.elapsed().as_millis() as u64;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    "redis-cli command failed.".to_string()
                } else {
                    stderr
                });
            }
            Ok(parse_redis_lines_result(
                &String::from_utf8_lossy(&out.stdout),
                elapsed,
            ))
        }
        _ => Err(format!("Unsupported database engine '{engine}'.")),
    }
}

pub fn list_tables(workspace: &Path, conn: &DbConnection) -> Result<Vec<String>, String> {
    let engine = normalize_engine(&conn.engine);
    let query = match engine {
        "sqlite" => {
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name;"
        }
        "postgres" => {
            "SELECT table_schema || '.' || table_name AS table_name FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY 1;"
        }
        "mysql" => "SHOW TABLES;",
        "redis" => "KEYS *",
        _ => return Ok(Vec::new()),
    };
    let result = run_query(workspace, conn, query)?;
    let tables = result
        .rows
        .into_iter()
        .filter_map(|r| r.into_iter().next())
        .filter(|s| !s.trim().is_empty() && s != "(nil)")
        .collect();
    Ok(tables)
}

pub fn parse_redis_database_indexes(raw: &str) -> Vec<String> {
    raw.lines()
        .filter_map(|line| {
            let head = line.trim().split(':').next()?.trim();
            let idx = head.strip_prefix("db")?;
            if !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit()) {
                Some(idx.to_string())
            } else {
                None
            }
        })
        .collect()
}

pub fn list_databases(workspace: &Path, conn: &DbConnection) -> Result<Vec<String>, String> {
    let engine = normalize_engine(&conn.engine);
    match engine {
        "sqlite" => {
            let target = conn.target.trim();
            if target.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![target.to_string()])
            }
        }
        "postgres" => {
            let result = run_query(
                workspace,
                conn,
                "SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname;",
            )?;
            Ok(result
                .rows
                .into_iter()
                .filter_map(|r| r.into_iter().next())
                .filter(|s| !s.trim().is_empty())
                .collect())
        }
        "mysql" => {
            let result = run_query(workspace, conn, "SHOW DATABASES;")?;
            Ok(result
                .rows
                .into_iter()
                .filter_map(|r| r.into_iter().next())
                .filter(|s| !s.trim().is_empty())
                .collect())
        }
        "redis" => {
            let result = run_query(workspace, conn, "INFO keyspace")?;
            Ok(parse_redis_database_indexes(&result.raw_output))
        }
        _ => Ok(Vec::new()),
    }
}

pub fn test_connection(workspace: &Path, conn: &DbConnection) -> Result<String, String> {
    let engine = normalize_engine(&conn.engine);
    let (probe, label) = match engine {
        "sqlite" => {
            let db_path = resolve_sqlite_target(workspace, &conn.target)?;
            if !Path::new(&db_path).exists() {
                return Err(format!(
                    "SQLite file not found: '{}'. Check the path relative to the workspace.",
                    conn.target.trim()
                ));
            }
            ("SELECT sqlite_version();", "SQLite")
        }
        "postgres" => ("SELECT version();", "PostgreSQL"),
        "mysql" => ("SELECT VERSION();", "MySQL"),
        "redis" => ("PING", "Redis"),
        _ => return Err(format!("Unsupported database engine '{engine}'.")),
    };
    let result = run_query(workspace, conn, probe)?;
    let detail = result
        .rows
        .iter()
        .find_map(|r| r.first().cloned())
        .or_else(|| result.raw_output.lines().next().map(|s| s.to_string()))
        .unwrap_or_default();
    let detail = detail.trim();
    let summary: String = detail.chars().take(120).collect();
    if summary.is_empty() {
        Ok(format!("Connected to {label}"))
    } else {
        Ok(format!("Connected to {label}: {summary}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parses_sqlite_json_tsv_and_redis_outputs() {
        let sqlite_res =
            parse_sqlite_json_result(r#"[{"id":1,"name":"Alice"},{"id":2,"name":null}]"#, 4);
        assert_eq!(sqlite_res.row_count, 2);
        assert_eq!(sqlite_res.columns.len(), 2);

        let tsv_res = parse_tsv_table_result("id\temail\n1\ta@b.com\n2\tc@d.com\n", 7);
        assert_eq!(tsv_res.columns, vec!["id", "email"]);
        assert_eq!(tsv_res.rows.len(), 2);
        assert_eq!(tsv_res.rows[0], vec!["1", "a@b.com"]);

        let redis_res = parse_redis_lines_result("session:1\nsession:2\n", 2);
        assert_eq!(redis_res.row_count, 2);
        assert_eq!(redis_res.rows[1], vec!["session:2"]);
    }

    #[test]
    fn discovers_sqlite_and_persists_connections() {
        let ws: PathBuf = std::env::temp_dir().join(format!("darkdev-db-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(ws.join("data")).unwrap();
        fs::write(ws.join("data/dev.sqlite3"), b"").unwrap();

        let initial = list_connections(&ws);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].engine, "sqlite");
        assert_eq!(initial[0].target, "data/dev.sqlite3");

        let saved = save_connection(
            &ws,
            DbConnectionInput {
                id: None,
                name: "Local Postgres".to_string(),
                engine: "postgresql".to_string(),
                target: "postgres://localhost:5432/app".to_string(),
                host: None,
                port: None,
                database: None,
                username: None,
                password: None,
            },
        )
        .unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].engine, "postgres");

        let id = saved[0].id.clone();
        let after_del = delete_connection(&ws, &id).unwrap();
        assert_eq!(after_del.len(), 1);

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn parses_structured_connection_urls() {
        let parsed =
            parse_connection_url("postgres://alice:s3cr%40t@db.local:6543/app_db?sslmode=require")
                .unwrap();
        assert_eq!(parsed.host, "db.local");
        assert_eq!(parsed.port, Some(6543));
        assert_eq!(parsed.username, "alice");
        assert_eq!(parsed.password, "s3cr@t");
        assert_eq!(parsed.database, "app_db");

        let redis = parse_connection_url("redis://:pw@127.0.0.1:6379/2").unwrap();
        assert_eq!(redis.host, "127.0.0.1");
        assert_eq!(redis.port, Some(6379));
        assert_eq!(redis.username, "");
        assert_eq!(redis.password, "pw");
        assert_eq!(redis.database, "2");
    }

    #[test]
    fn saves_and_updates_structured_server_connections() {
        let ws: PathBuf =
            std::env::temp_dir().join(format!("darkdev-db-structured-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();

        let first = save_connection(
            &ws,
            DbConnectionInput {
                id: None,
                name: "Dev PG".to_string(),
                engine: "postgres".to_string(),
                target: String::new(),
                host: Some("localhost".to_string()),
                port: Some(5432),
                database: Some("app".to_string()),
                username: Some("postgres".to_string()),
                password: Some("secret".to_string()),
            },
        )
        .unwrap();
        assert_eq!(first.len(), 1);
        let id = first[0].id.clone();
        assert_eq!(first[0].host, "localhost");
        assert_eq!(first[0].port, Some(5432));

        let updated = save_connection(
            &ws,
            DbConnectionInput {
                id: Some(id.clone()),
                name: "Dev PG Renamed".to_string(),
                engine: "postgres".to_string(),
                target: String::new(),
                host: Some("127.0.0.1".to_string()),
                port: Some(5433),
                database: Some("app2".to_string()),
                username: Some("admin".to_string()),
                password: Some("next".to_string()),
            },
        )
        .unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].name, "Dev PG Renamed");
        assert_eq!(updated[0].port, Some(5433));

        let after_del = delete_connection(&ws, &id).unwrap();
        assert_eq!(after_del.len(), 0);

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn resolves_db_cli_fallback_and_keg_prefixes() {
        assert_eq!(
            resolve_db_cli_bin("definitely-not-a-real-db-cli"),
            "definitely-not-a-real-db-cli"
        );
        assert!(keg_prefix_matches("psql", "postgresql@17"));
        assert!(keg_prefix_matches("psql", "libpq"));
        assert!(keg_prefix_matches("mysql", "mysql-client"));
        assert!(keg_prefix_matches("redis-cli", "redis"));
        assert!(!keg_prefix_matches("psql", "redis"));
    }

    #[test]
    fn parses_redis_database_indexes() {
        let raw = "db0:keys=2,expires=0,avg_ttl=0\r\ndb2:keys=1,expires=1,avg_ttl=10\nnoise";
        assert_eq!(parse_redis_database_indexes(raw), vec!["0", "2"]);
    }
}
