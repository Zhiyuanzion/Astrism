use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Aria2GlobalStat {
    pub download_speed: u64,
    pub upload_speed: u64,
    pub num_active: u64,
    pub num_waiting: u64,
    pub num_stopped: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aria2Task {
    pub gid: String,
    pub status: String,
    pub name: String,
    pub uri: Option<String>,
    pub file_path: Option<String>,
    pub dir: Option<String>,
    pub total_length: u64,
    pub completed_length: u64,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub connections: u64,
    pub num_files: usize,
    pub progress_pct: f64,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aria2Overview {
    pub stat: Aria2GlobalStat,
    pub active: Vec<Aria2Task>,
    pub waiting: Vec<Aria2Task>,
    pub stopped: Vec<Aria2Task>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Aria2HistoryItem {
    pub gid: String,
    pub name: String,
    pub uri: Option<String>,
    pub dir: Option<String>,
    pub file_path: Option<String>,
    pub total_length: u64,
    pub completed_length: u64,
    pub status: String,
    pub error_message: Option<String>,
    pub recorded_at: u64,
    #[serde(default)]
    pub file_exists: bool,
}

impl Default for Aria2HistoryItem {
    fn default() -> Self {
        Self {
            gid: String::new(),
            name: String::new(),
            uri: None,
            dir: None,
            file_path: None,
            total_length: 0,
            completed_length: 0,
            status: "complete".to_string(),
            error_message: None,
            recorded_at: 0,
            file_exists: false,
        }
    }
}
