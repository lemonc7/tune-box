use std::time::Duration;

use crate::{domain::music::MusicResult, domain::music::SearchRequest};
use garde::Validate;

use crate::{
    domain::error::{DownloadError, ServiceError},
    domain::music::provider::ResolvePurpose,
    domain::net::validate_public_url,
};

use crate::domain::Service;

// 校验试听目标时允许花在 DNS 上的最长时间。
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);

/// A page is cached independently so growing a result list only fetches new pages.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::domain) struct SearchCacheKey {
    provider: String,
    query: String,
    page: i64,
    limit: i64,
}

impl Service {
    pub async fn search(&self, mut request: SearchRequest) -> Result<MusicResult, ServiceError> {
        request.query = request.query.trim().to_owned();
        request
            .validate()
            .map_err(|error| ServiceError::InvalidRequest(error.to_string()))?;
        let provider = self.provider(&request.provider)?;
        let key = SearchCacheKey {
            provider: request.provider,
            query: request.query,
            page: request.page,
            limit: request.limit,
        };
        if let Some(result) = self.search_cache.get(&key).await {
            return Ok(result);
        }
        // Only successful pages are cached: a failed upstream request remains retryable.
        let result = provider.search(&key.query, key.page, key.limit).await?;
        self.search_cache.insert(key, result.clone()).await;
        Ok(result)
    }

    pub async fn preview(
        &self,
        provider: &str,
        track_id: &str,
        range: Option<&str>,
    ) -> Result<reqwest::Response, ServiceError> {
        let resource = self
            .provider(provider)?
            .resolve(track_id, ResolvePurpose::Preview)
            .await?;

        // 资源链接来自 provider 或第三方解析服务，不做校验就请求会把这台机器变成
        // 可以被外部操纵的代理。响应体会原样回显给调用方，所以这里比下载路径更关键。
        let url = reqwest::Url::parse(&resource.url).map_err(|_| DownloadError::InvalidUrl)?;
        validate_public_url(&url, RESOLVE_TIMEOUT)
            .await
            .map_err(DownloadError::from)?;

        let mut request = self.preview_client.get(url);
        for (name, value) in resource.headers {
            // 不允许上游通过 Host 头把请求指到别的地方。
            if name.eq_ignore_ascii_case(reqwest::header::HOST.as_str()) {
                continue;
            }
            request = request.header(name, value);
        }
        if let Some(range) = range {
            request = request.header(reqwest::header::RANGE, range);
        }
        Ok(request.send().await.map_err(DownloadError::from)?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        db::{self, Repository},
        domain::download::tagging::Embedder,
        domain::download::transfer::Downloader,
        domain::error::ProviderError,
        domain::music::Track,
        domain::music::provider::{Provider, ResolvedResource},
    };
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    type Calls = Arc<Mutex<Vec<(String, i64, i64)>>>;
    struct SearchProvider(Calls);

    #[async_trait::async_trait]
    impl Provider for SearchProvider {
        fn id(&self) -> &'static str {
            "test"
        }
        async fn search(
            &self,
            query: &str,
            page: i64,
            limit: i64,
        ) -> Result<MusicResult, ProviderError> {
            self.0.lock().unwrap().push((query.to_owned(), page, limit));
            if query == "failure" {
                return Err(ProviderError::InvalidResponse("unavailable".to_owned()));
            }
            let start = if query == "duplicate" {
                0
            } else {
                (page - 1) * limit
            };
            let tracks = if query == "empty" && page > 1 {
                Vec::new()
            } else {
                (start..(start + limit).min(65))
                    .map(|id| Track {
                        id: id.to_string(),
                        provider: "test".to_owned(),
                        name: format!("song {id}"),
                        artists: Vec::new(),
                        album: String::new(),
                        album_artist: String::new(),
                        date: String::new(),
                        cover_url: String::new(),
                        track_number: String::new(),
                        disc_number: String::new(),
                    })
                    .collect()
            };
            Ok(MusicResult {
                provider: "test".to_owned(),
                query: query.to_owned(),
                page,
                limit,
                total: 65,
                tracks,
            })
        }
        async fn resolve(
            &self,
            _: &str,
            _: ResolvePurpose,
        ) -> Result<ResolvedResource, ProviderError> {
            unreachable!()
        }
        async fn lyrics(&self, _: &str) -> Result<String, ProviderError> {
            unreachable!()
        }
    }

    pub(crate) async fn fixture() -> (Service, Calls, Repository) {
        let calls = Calls::default();
        let providers = HashMap::from([(
            "test".to_owned(),
            Box::new(SearchProvider(calls.clone())) as Box<dyn Provider>,
        )]);
        let repository = Repository::new(db::connect_memory().await.unwrap());
        let client = reqwest::Client::new();
        (
            Service::new(
                repository.clone(),
                providers,
                Downloader::new(client.clone(), std::env::temp_dir(), 1024),
                client,
                Embedder::new(Duration::from_secs(1)).unwrap(),
            ),
            calls,
            repository,
        )
    }
    fn request(query: &str, page: i64, limit: i64) -> SearchRequest {
        SearchRequest {
            provider: "test".to_owned(),
            query: query.to_owned(),
            page,
            limit,
        }
    }

    #[tokio::test]
    async fn caches_normalized_queries_but_separates_pages_and_limits() {
        let (service, calls, _) = fixture().await;
        let first = service.search(request(" song ", 1, 20)).await.unwrap();
        assert_eq!(first, service.search(request("song", 1, 20)).await.unwrap());
        service.search(request("song", 2, 20)).await.unwrap();
        service.search(request("song", 1, 10)).await.unwrap();
        assert_eq!(calls.lock().unwrap().len(), 3);
        service.search_cache.invalidate_all();
        service.search(request("song", 1, 20)).await.unwrap();
        assert_eq!(calls.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn does_not_cache_failures_or_forward_invalid_requests() {
        let (service, calls, _) = fixture().await;
        for _ in 0..2 {
            assert!(service.search(request("failure", 1, 20)).await.is_err());
        }
        assert!(service.search(request(" ", 1, 20)).await.is_err());
        assert!(service.search(request("song", 0, 20)).await.is_err());
        let mut invalid = request("song", 1, 20);
        invalid.provider = "unknown".to_owned();
        assert!(service.search(invalid).await.is_err());
        assert_eq!(calls.lock().unwrap().len(), 2);
    }
}
