use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const KANBAN_REL_PATH: &str = ".darkdev/kanban.json";
const MAX_CARDS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KanbanCard {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub column: String,
    pub priority: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub source_issue_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KanbanBoard {
    #[serde(default)]
    pub cards: Vec<KanbanCard>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KanbanCardInput {
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub column: String,
    #[serde(default)]
    pub priority: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub file_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KanbanImportResult {
    pub board: KanbanBoard,
    pub imported_count: usize,
}

#[derive(Debug, Deserialize)]
struct SquadIssueRecord {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    severity: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    from_role: String,
    #[serde(default)]
    to_role: String,
}

fn board_file_path(workspace: &Path) -> PathBuf {
    workspace.join(KANBAN_REL_PATH)
}

pub fn normalize_column(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "in_progress" | "in-progress" | "doing" => "in_progress",
        "review" | "in_review" => "review",
        "done" | "completed" => "done",
        _ => "backlog",
    }
}

pub fn normalize_priority(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" | "critical" | "blocker" => "high",
        "low" => "low",
        _ => "medium",
    }
}

fn sanitize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for raw in tags {
        let clean = raw.trim().to_string();
        if clean.is_empty() || out.iter().any(|t: &String| t.eq_ignore_ascii_case(&clean)) {
            continue;
        }
        out.push(clean.chars().take(24).collect());
        if out.len() >= 6 {
            break;
        }
    }
    out
}

fn generate_card_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("card-{:x}", nanos)
}

pub fn load_board(workspace: &Path) -> Result<KanbanBoard, String> {
    let path = board_file_path(workspace);
    if !path.is_file() {
        return Ok(KanbanBoard::default());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    let mut board: KanbanBoard = serde_json::from_str(&raw).unwrap_or_default();
    for card in &mut board.cards {
        card.column = normalize_column(&card.column).to_string();
        card.priority = normalize_priority(&card.priority).to_string();
    }
    Ok(board)
}

fn save_board(workspace: &Path, board: &KanbanBoard) -> Result<(), String> {
    let path = board_file_path(workspace);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create .darkdev directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(board)
        .map_err(|err| format!("Failed to serialize Kanban board: {err}"))?;
    fs::write(&path, json).map_err(|err| format!("Failed to write {}: {err}", path.display()))
}

pub fn upsert_card(workspace: &Path, input: KanbanCardInput) -> Result<KanbanBoard, String> {
    let title = input.title.trim().to_string();
    if title.is_empty() {
        return Err("Card title cannot be empty.".to_string());
    }
    let mut board = load_board(workspace)?;
    let now = Utc::now().to_rfc3339();
    let column = normalize_column(&input.column).to_string();
    let priority = normalize_priority(&input.priority).to_string();
    let description = input.description.trim().to_string();
    let tags = sanitize_tags(input.tags);
    let file_path = input
        .file_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(existing_id) = input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(card) = board.cards.iter_mut().find(|c| c.id == existing_id) {
            card.title = title;
            card.description = description;
            card.column = column;
            card.priority = priority;
            card.tags = tags;
            card.file_path = file_path;
            card.updated_at = now;
            save_board(workspace, &board)?;
            return Ok(board);
        }
    }

    if board.cards.len() >= MAX_CARDS {
        return Err(format!("Kanban board limit reached ({MAX_CARDS} cards)."));
    }

    board.cards.insert(
        0,
        KanbanCard {
            id: generate_card_id(),
            title,
            description,
            column,
            priority,
            tags,
            file_path,
            source_issue_id: None,
            created_at: now.clone(),
            updated_at: now,
        },
    );
    save_board(workspace, &board)?;
    Ok(board)
}

pub fn move_card(workspace: &Path, card_id: &str, column: &str) -> Result<KanbanBoard, String> {
    let mut board = load_board(workspace)?;
    let target_col = normalize_column(column).to_string();
    let Some(pos) = board.cards.iter().position(|c| c.id == card_id) else {
        return Err(format!("Card '{card_id}' not found."));
    };
    let mut card = board.cards.remove(pos);
    card.column = target_col;
    card.updated_at = Utc::now().to_rfc3339();
    board.cards.insert(0, card);
    save_board(workspace, &board)?;
    Ok(board)
}

pub fn delete_card(workspace: &Path, card_id: &str) -> Result<KanbanBoard, String> {
    let mut board = load_board(workspace)?;
    let before = board.cards.len();
    board.cards.retain(|c| c.id != card_id);
    if board.cards.len() != before {
        save_board(workspace, &board)?;
    }
    Ok(board)
}

pub fn import_squad_issues(workspace: &Path) -> Result<KanbanImportResult, String> {
    let mut board = load_board(workspace)?;
    let squad_dir = workspace.join(".darkdev").join("squad");
    if !squad_dir.is_dir() {
        return Ok(KanbanImportResult {
            board,
            imported_count: 0,
        });
    }

    let mut imported_count = 0usize;
    let now = Utc::now().to_rfc3339();

    if let Ok(entries) = fs::read_dir(&squad_dir) {
        for entry in entries.flatten() {
            let session_dir = entry.path();
            if !session_dir.is_dir() {
                continue;
            }
            let slug = entry.file_name().to_string_lossy().to_string();
            let issues_path = session_dir.join("issues.json");
            if !issues_path.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&issues_path) else {
                continue;
            };
            let Ok(issues) = serde_json::from_str::<Vec<SquadIssueRecord>>(&raw) else {
                continue;
            };

            for issue in issues {
                if issue.status.eq_ignore_ascii_case("resolved")
                    || issue.status.eq_ignore_ascii_case("closed")
                {
                    continue;
                }
                let source_key = format!("{slug}:{}", issue.id);
                if board
                    .cards
                    .iter()
                    .any(|c| c.source_issue_id.as_deref() == Some(source_key.as_str()))
                {
                    continue;
                }
                if board.cards.len() >= MAX_CARDS {
                    break;
                }

                let title = if issue.title.trim().is_empty() {
                    format!("Squad issue {}", issue.id)
                } else {
                    issue.title.trim().to_string()
                };
                let mut tags = vec!["squad".to_string()];
                if !issue.to_role.trim().is_empty() {
                    tags.push(issue.to_role.trim().to_string());
                } else if !issue.from_role.trim().is_empty() {
                    tags.push(issue.from_role.trim().to_string());
                }

                board.cards.insert(
                    0,
                    KanbanCard {
                        id: generate_card_id(),
                        title,
                        description: issue.detail.trim().to_string(),
                        column: "backlog".to_string(),
                        priority: normalize_priority(&issue.severity).to_string(),
                        tags: sanitize_tags(tags),
                        file_path: None,
                        source_issue_id: Some(source_key),
                        created_at: now.clone(),
                        updated_at: now.clone(),
                    },
                );
                imported_count += 1;
            }
        }
    }

    if imported_count > 0 {
        save_board(workspace, &board)?;
    }
    Ok(KanbanImportResult {
        board,
        imported_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darkdev-kanban-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn upsert_move_and_delete_cards_persist_cleanly() {
        let ws = temp_dir("crud");
        assert!(load_board(&ws).unwrap().cards.is_empty());

        let board = upsert_card(
            &ws,
            KanbanCardInput {
                id: None,
                title: "Implement Docker panel".to_string(),
                description: "List containers via native docker CLI".to_string(),
                column: "backlog".to_string(),
                priority: "high".to_string(),
                tags: vec!["docker".to_string(), "p1".to_string(), "Docker".to_string()],
                file_path: Some("src-tauri/src/lib.rs".to_string()),
            },
        )
        .unwrap();
        assert_eq!(board.cards.len(), 1);
        assert_eq!(board.cards[0].tags, vec!["docker", "p1"]);
        let id = board.cards[0].id.clone();

        let moved = move_card(&ws, &id, "in_progress").unwrap();
        assert_eq!(moved.cards[0].column, "in_progress");

        let updated = upsert_card(
            &ws,
            KanbanCardInput {
                id: Some(id.clone()),
                title: "Implement Docker Engine".to_string(),
                description: String::new(),
                column: "review".to_string(),
                priority: "low".to_string(),
                tags: vec![],
                file_path: None,
            },
        )
        .unwrap();
        assert_eq!(updated.cards[0].title, "Implement Docker Engine");
        assert_eq!(updated.cards[0].column, "review");
        assert_eq!(updated.cards[0].priority, "low");

        let after_delete = delete_card(&ws, &id).unwrap();
        assert!(after_delete.cards.is_empty());

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn import_squad_issues_imports_open_only_and_deduplicates() {
        let ws = temp_dir("squad-import");
        let session = ws.join(".darkdev/squad/demo-feature");
        fs::create_dir_all(&session).unwrap();
        fs::write(
            session.join("issues.json"),
            r#"[
              {"id":"iss-1","title":"Fix null check","detail":"Guard workspace root","severity":"critical","status":"open","to_role":"engineer"},
              {"id":"iss-2","title":"Already fixed","detail":"Done","severity":"low","status":"resolved","to_role":"qa"}
            ]"#,
        )
        .unwrap();

        let first = import_squad_issues(&ws).unwrap();
        assert_eq!(first.imported_count, 1);
        assert_eq!(first.board.cards.len(), 1);
        assert_eq!(first.board.cards[0].priority, "high");
        assert_eq!(
            first.board.cards[0].source_issue_id.as_deref(),
            Some("demo-feature:iss-1")
        );

        let second = import_squad_issues(&ws).unwrap();
        assert_eq!(second.imported_count, 0);
        assert_eq!(second.board.cards.len(), 1);

        let _ = fs::remove_dir_all(&ws);
    }
}
