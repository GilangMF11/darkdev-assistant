use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Maximum number of stored messages (user + model).
pub const MAX_TURNS: usize = 12;
/// Maximum total characters kept in memory.
pub const MAX_CHARS: usize = 6_000;
/// Maximum characters stored for a single message.
pub const MAX_TURN_CHARS: usize = 2_000;
/// Clear stale context after this idle period.
pub const MAX_IDLE_SECS: u64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    User,
    Model,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: ChatRole,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMemoryStatus {
    pub turns: usize,
    pub chars: usize,
}

/// Small in-memory conversation buffer. Intentionally not persisted to disk.
pub struct ChatMemory {
    turns: VecDeque<ChatTurn>,
    last_activity: Instant,
}

impl Default for ChatMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatMemory {
    pub fn new() -> Self {
        Self {
            turns: VecDeque::new(),
            last_activity: Instant::now(),
        }
    }

    /// Returns the current history, clearing it first when it has gone stale.
    pub fn snapshot(&mut self) -> Vec<ChatTurn> {
        self.reset_if_stale(Duration::from_secs(MAX_IDLE_SECS));
        self.turns.iter().cloned().collect()
    }

    pub fn push_exchange(&mut self, user: &str, model: &str) {
        self.turns.push_back(ChatTurn {
            role: ChatRole::User,
            text: truncate(user, MAX_TURN_CHARS),
        });
        self.turns.push_back(ChatTurn {
            role: ChatRole::Model,
            text: truncate(model, MAX_TURN_CHARS),
        });
        self.last_activity = Instant::now();
        self.trim();
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.last_activity = Instant::now();
    }

    pub fn status(&self) -> ChatMemoryStatus {
        ChatMemoryStatus {
            turns: self.turns.len(),
            chars: self.total_chars(),
        }
    }

    pub fn len(&self) -> usize {
        self.turns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn total_chars(&self) -> usize {
        self.turns
            .iter()
            .map(|turn| turn.text.chars().count())
            .sum()
    }

    pub fn reset_if_stale(&mut self, max_idle: Duration) {
        if self.last_activity.elapsed() >= max_idle {
            self.turns.clear();
        }
    }

    fn trim(&mut self) {
        while self.turns.len() > MAX_TURNS {
            self.turns.pop_front();
        }
        while self.total_chars() > MAX_CHARS && self.turns.len() > 1 {
            self.turns.pop_front();
        }
    }
}

fn truncate(value: &str, max: usize) -> String {
    let trimmed = value.trim();
    let mut out: String = trimmed.chars().take(max).collect();
    if trimmed.chars().count() > max {
        out.push('…');
    }
    out
}

pub type SharedChatMemory = Arc<Mutex<ChatMemory>>;

pub fn new_shared_chat_memory() -> SharedChatMemory {
    Arc::new(Mutex::new(ChatMemory::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_exchanges_in_order() {
        let mut memory = ChatMemory::new();
        memory.push_exchange("halo", "meow");

        let history = memory.snapshot();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].role, ChatRole::User);
        assert_eq!(history[0].text, "halo");
        assert_eq!(history[1].role, ChatRole::Model);
        assert_eq!(history[1].text, "meow");
    }

    #[test]
    fn caps_turn_count_and_total_chars() {
        let mut memory = ChatMemory::new();
        for index in 0..20 {
            memory.push_exchange(&format!("user-{index}"), &format!("model-{index}"));
        }

        assert!(memory.len() <= MAX_TURNS);
        assert!(memory.total_chars() <= MAX_CHARS);
    }

    #[test]
    fn truncates_very_long_messages() {
        let long_user = "u".repeat(MAX_TURN_CHARS + 50);
        let long_model = "m".repeat(MAX_TURN_CHARS + 50);
        let mut memory = ChatMemory::new();
        memory.push_exchange(&long_user, &long_model);

        let history = memory.snapshot();
        assert!(history[0].text.chars().count() <= MAX_TURN_CHARS + 1);
        assert!(history[1].text.chars().count() <= MAX_TURN_CHARS + 1);
        assert!(memory.total_chars() <= MAX_CHARS);
    }

    #[test]
    fn clear_and_status_work() {
        let mut memory = ChatMemory::new();
        memory.push_exchange("a", "b");
        assert_eq!(memory.status().turns, 2);

        memory.clear();
        assert!(memory.is_empty());
        assert_eq!(memory.status().turns, 0);
        assert_eq!(memory.status().chars, 0);
    }

    #[test]
    fn roles_serialize_to_gemini_names() {
        assert_eq!(serde_json::to_value(ChatRole::User).unwrap(), "user");
        assert_eq!(serde_json::to_value(ChatRole::Model).unwrap(), "model");
    }
}
