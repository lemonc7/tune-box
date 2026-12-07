pub(crate) mod provider;
pub(crate) mod service;

use garde::Validate;
use serde::{Deserialize, Serialize};

use super::validation::non_blank;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Metadata {
    pub name: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_artist: String,
    pub date: String,
    pub cover_url: String,
    #[serde(default)]
    pub track_number: String,
    #[serde(default)]
    pub disc_number: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MusicResult {
    pub provider: String,
    pub query: String,
    pub page: i64,
    pub limit: i64,
    pub total: usize,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_artist: String,
    pub date: String,
    pub cover_url: String,
    #[serde(default)]
    pub track_number: String,
    #[serde(default)]
    pub disc_number: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Validate, PartialEq, Eq)]
pub struct SearchRequest {
    #[garde(custom(non_blank))]
    pub provider: String,
    // 关键词会拼进上游搜索地址，限制长度避免构造出超长请求。
    #[garde(custom(non_blank), length(max = 128))]
    #[serde(rename = "q")]
    pub query: String,
    #[garde(range(min = 1))]
    pub page: i64,
    #[garde(range(min = 1, max = 100))]
    pub limit: i64,
}
