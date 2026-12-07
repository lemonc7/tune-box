pub(crate) mod download;
pub(crate) mod error;
pub(crate) mod library;
pub(crate) mod music;
pub(crate) mod net;
pub(crate) mod validation;

use std::collections::HashMap;
use tokio::sync::Mutex;

use self::{
    download::{tagging::Embedder, transfer::Downloader},
    error::ServiceError,
    music::{MusicResult, provider::Provider, service::SearchCacheKey},
};
use crate::db::Repository;

pub struct Service {
    repository: Repository,
    providers: HashMap<String, Box<dyn Provider>>,
    downloader: Downloader,
    preview_client: reqwest::Client,
    search_cache: moka::future::Cache<SearchCacheKey, MusicResult>,
    embedder: Embedder,
    // 串行化曲库扫描，歌曲发布和歌曲删除，保证文件系统和数据库视图一致
    library_lock: Mutex<()>,
}

impl Service {
    pub fn new(
        repository: Repository,
        providers: HashMap<String, Box<dyn Provider>>,
        downloader: Downloader,
        preview_client: reqwest::Client,
        embedder: Embedder,
    ) -> Self {
        Self {
            repository,
            providers,
            downloader,
            preview_client,
            search_cache: moka::future::Cache::builder()
                .max_capacity(512)
                .time_to_live(std::time::Duration::from_secs(300))
                .build(),
            embedder,
            library_lock: Mutex::new(()),
        }
    }

    fn provider(&self, name: &str) -> Result<&dyn Provider, ServiceError> {
        self.providers
            .get(name)
            .map(|v| v.as_ref())
            .ok_or(ServiceError::InvalidProvider)
    }

    pub fn providers(&self) -> Vec<String> {
        let mut providers = self
            .providers
            .values()
            .map(|v| v.id().to_owned())
            .collect::<Vec<_>>();
        providers.sort_unstable();
        providers
    }
}
