pub(crate) mod events;
pub(crate) mod manager;
pub(crate) mod repository;
mod service;
mod state;
pub(crate) mod tagging;
pub(crate) mod transfer;

use garde::Validate;
use serde::{Deserialize, Serialize};

use super::validation::non_blank;

use super::music::Metadata;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    Pending,
    Resolving,
    Downloading,
    Downloaded,
    Tagging,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadCategory {
    Active,
    Attention,
    History,
    Queue,
}

#[derive(Debug, Serialize)]
pub(crate) struct DownloadSnapshot {
    pub tasks: Vec<DownloadTask>,
    pub next_cursor: Option<DownloadCursor>,
    pub attention_count: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct DownloadCursor {
    // For the queue, this carries the status group instead of a timestamp.
    pub sort_time: String,
    pub id: i64,
}

#[derive(Debug, Serialize)]
pub(crate) struct DownloadTask {
    pub id: i64,
    pub version: i64,
    pub provider: String,
    pub metadata: Metadata,
    pub status: Status,
    pub downloaded_bytes: i64,
    pub total_bytes: Option<i64>,
    pub next_retry_at: Option<i64>,
    pub retry_count: i64,
    pub reuse_audio: bool,
    pub error_message: Option<String>,
    pub actions: Vec<DownloadAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Download {
    pub id: i64,
    pub provider: String,
    pub track_id: String,
    pub metadata: Metadata,
    pub status: Status,
    pub downloaded_bytes: i64,
    pub total_bytes: Option<i64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadPage {
    pub downloads: Vec<Download>,
    pub next_before_id: Option<i64>,
    pub attention_count: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
    Retry,
    Delete,
}

impl DownloadAction {
    pub const ALL: [Self; 5] = [
        Self::Pause,
        Self::Resume,
        Self::Cancel,
        Self::Retry,
        Self::Delete,
    ];

    pub fn allows(self, status: Status) -> bool {
        match self {
            Self::Pause => matches!(
                status,
                Status::Pending | Status::Resolving | Status::Downloading
            ),
            Self::Resume => status == Status::Paused,
            Self::Cancel => !matches!(
                status,
                Status::Completed | Status::Failed | Status::Cancelled
            ),
            Self::Retry => matches!(status, Status::Failed | Status::Cancelled),
            Self::Delete => matches!(
                status,
                Status::Completed | Status::Failed | Status::Cancelled
            ),
        }
    }
}

// 高频进度直接更新界面；低频状态变化只通知客户端重新读取数据库。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadEvent {
    Progress {
        id: i64,
        version: i64,
        downloaded_bytes: i64,
        total_bytes: Option<i64>,
    },
    Changed {
        id: i64,
    },
}

#[topcoat::runtime::record]
#[derive(Debug, Clone, Deserialize, Serialize, Validate, PartialEq, Eq)]
pub struct CreateDownloadRequest {
    #[garde(custom(non_blank))]
    pub provider: String,
    // track_id 会拼进上游解析地址，限制长度避免构造出超长请求。
    #[garde(custom(non_blank), length(max = 64))]
    pub track_id: String,
    // 歌名会进入文件路径，sanitize 时会截断；这里限制长度只是避免数据库里存下超长元数据。
    #[garde(custom(non_blank), length(max = 256))]
    pub name: String,
    #[garde(inner(custom(non_blank)))]
    #[serde(default)]
    pub artists: Vec<String>,
    #[garde(skip)]
    #[serde(default)]
    pub album: String,
    #[garde(skip)]
    #[serde(default)]
    pub album_artist: String,
    #[garde(skip)]
    #[serde(default)]
    pub date: String,
    #[garde(skip)]
    #[serde(default)]
    pub cover_url: String,
    #[garde(skip)]
    #[serde(default)]
    pub track_number: String,
    #[garde(skip)]
    #[serde(default)]
    pub disc_number: String,
}
