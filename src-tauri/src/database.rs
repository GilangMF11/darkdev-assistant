use crate::agent::resolve_workspace_path;
use crate::platform::hide_console_window;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

const DB_CONFIG_REL_PATH: &str = ".darkdev/databases.json";
const MAX_CONNECTIONS: usize = 50;
const MAX_RESULT_ROWS: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DbConnection {
    pub id: String,
    pub name: String,
    pub engine: String, // "sqlite" | "postgres" | "mysql" | "redis"
    pub target: String, // file path for sqlite, URL for postgres/mysql/redis
    #[serde(default = "default_source")]
    pub source: String, // "workspace" | "discovered"
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbConnectionInput {
    pub id: Option<String>,
    pub name: String,
    pub engine: String,
    pub target: String,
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

fn scan_sqlite_files(workspace: &Path, dir: &Path, depth: usize, out: &mut Vec<DbConnection>) {
    if depth > 3 || out.len() >= 15 || !dir.is_dir() {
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
            if matches!(ext.to_ascii_lowercase().as_str(), "sqlite" | "sqlite3" | "db") {
                if let Ok(rel) = path.strip_prefix(workspace) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    out.push(DbConnection {
                        id: format!("sqlite-auto-{rel_str}"),
                        name,
                        engine: "sqlite".to_string(),
                        target: rel_str,
                        source: "discovered".to_string(),
                    });
                }
            }
        }
    }
}

pub fn list_connections(workspace: &Path) -> Vec<DbConnection> {
    let mut out = load_saved_connections(workspace);
    let mut discovered = Vec::new();
    scan_sqlite_files(workspace, workspace, 0, &mut discovered);
    for item in discovered {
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

    if name.is_empty() {
        return Err("Connection name is required.".to_string());
    }
    if target.is_empty() {
        return Err("File path or connection URL is required.".to_string());
    }

    let mut saved = load_saved_connections(workspace);
    if let Some(existing_id) = input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(conn) = saved.iter_mut().find(|c| c.id == existing_id) {
            conn.name = name;
            conn.engine = engine;
            conn.target = target;
            save_connections(workspace, &saved)?;
            return Ok(list_connections(workspace));
        }
    }

    if saved.len() >= MAX_CONNECTIONS {
        return Err(format!("Database connection limit reached ({MAX_CONNECTIONS})."));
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
        rows: trimmed.lines().take(MAX_RESULT_ROWS).map(|l| vec![l.to_string()]).collect(),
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
            let mut cmd = Command::new("sqlite3");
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
            let mut cmd = Command::new("psql");
            cmd.args([
                conn.target.trim(),
                "-A",
                "-F",
                "\t",
                "-P",
                "footer=off",
                "-c",
                clean_query,
            ]);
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
            let mut cmd = Command::new("mysql");
            let target = conn.target.trim();
            if target.starts_with("mysql://") {
                cmd.args(["-B", "--uri", target, "-e", clean_query]);
            } else {
                cmd.args(["-B", target, "-e", clean_query]);
            }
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
            let mut cmd = Command::new("redis-cli");
            cmd.args(["--raw", "-u", conn.target.trim()]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parses_sqlite_json_tsv_and_redis_outputs() {
        let sqlite_res = parse_sqlite_json_result(
            r#"[{"id":1,"name":"Alice"},{"id":2,"name":null}]"#,
            4,
        );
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
}
