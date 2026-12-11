use std::collections::HashMap;

use crate::domain::music::{MusicResult, Track as SearchTrack};
use async_trait::async_trait;
use reqwest::{StatusCode, Url, header};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;
use time::{OffsetDateTime, UtcOffset};

use crate::{
    domain::error::ProviderError,
    domain::music::provider::{
        Provider, ResolvePurpose, ResolvedResource, USER_AGENT, decode_json_response,
        parse_api_url, read_limited_response,
    },
};

const MAX_EXTENDED_RESPONSE_BYTES: usize = 64 * 1024;

pub struct NeteaseProvider {
    client: reqwest::Client,
    base_url: Url,             // 自建API的地址, 用于搜索, 歌词和首次音频解析
    extended_resolve_url: Url, // 备用的音频解析地址, 首次音频解析未拿到可用地址时使用
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    code: i32,
    result: Option<SearchData>,
}

#[derive(Debug, Deserialize)]
struct SearchData {
    #[serde(rename = "songCount")]
    total: usize,
    #[serde(default)]
    songs: Vec<Track>,
}

#[derive(Debug, Deserialize)]
struct Track {
    id: i64,
    name: String,
    #[serde(default, rename = "ar")]
    artists: Vec<Artist>,
    #[serde(default, rename = "al")]
    album: Album,
    #[serde(default, rename = "publishTime")]
    publish_time: Option<i64>,
    #[serde(default)]
    no: u32,
    #[serde(default, deserialize_with = "flexible_optional_string")]
    cd: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Artist {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, Deserialize)]
struct Album {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "picUrl")]
    picture_url: String,
}

#[derive(Debug, Deserialize)]
struct LyricResponse {
    #[serde(default)]
    code: i32,
    lrc: Option<LyricData>,
}

#[derive(Debug, Deserialize)]
struct LyricData {
    #[serde(default)]
    lyric: String,
}

#[derive(Debug, Deserialize)]
struct DirectResolveResponse {
    #[serde(default)]
    code: i32,
    #[serde(default)]
    data: Vec<DirectResource>,
}

#[derive(Debug, Deserialize)]
struct DirectResource {
    id: i64,
    url: Option<String>,
    #[serde(default)]
    br: u32,
    #[serde(default, rename = "type")]
    format: Option<String>,
    #[serde(default, rename = "freeTrialInfo")]
    free_trial_info: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ExtendedResolveResponse {
    url: Option<String>,
    #[serde(default, deserialize_with = "flexible_optional_u64")]
    br: Option<u64>,
    #[serde(default, deserialize_with = "flexible_optional_u64")]
    size: Option<u64>,
    #[serde(default, rename = "type")]
    format: Option<String>,
    #[serde(default, alias = "msg", alias = "error")]
    message: Option<String>,
}

impl NeteaseProvider {
    pub fn new(
        client: reqwest::Client,
        base_url: &str,
        extended_resolve_url: &str,
    ) -> Result<Self, ProviderError> {
        let mut base_url = parse_api_url(base_url, "网易云API")?;
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }

        let extended_resolve_url = parse_api_url(extended_resolve_url, "网易云扩展解析API")?;

        Ok(Self {
            client,
            base_url,
            extended_resolve_url,
        })
    }

    fn api_url(&self, path: &str) -> Result<Url, ProviderError> {
        self.base_url
            .join(path.trim_start_matches('/'))
            .map_err(|error| {
                ProviderError::InvalidArgument(format!("解析网易云API地址失败: {error}"))
            })
    }

    // 调用自建API请求
    async fn get_api<T>(&self, path: &str, parameters: &[(&str, &str)]) -> Result<T, ProviderError>
    where
        T: DeserializeOwned,
    {
        let mut url = self.api_url(path)?;
        {
            let mut query = url.query_pairs_mut();
            for &(name, value) in parameters {
                query.append_pair(name, value);
            }
        }

        let response = self
            .client
            .get(url)
            .header(header::USER_AGENT, USER_AGENT)
            .send()
            .await?
            .error_for_status()?;

        decode_json_response(response, "网易云API").await
    }

    // 从自建API查音频地址
    async fn resolve_from_api(
        &self,
        track_id: &str,
        purpose: ResolvePurpose,
    ) -> Result<Option<String>, ProviderError> {
        let (path, quality) = match purpose {
            ResolvePurpose::Preview => ("song/url", ("br", "320000")),
            ResolvePurpose::Download => ("song/url/v1", ("level", "lossless")),
        };
        let response: DirectResolveResponse =
            self.get_api(path, &[("id", track_id), quality]).await?;
        ensure_api_success(response.code, "音频解析")?;
        let expected_id = track_id.parse::<i64>().map_err(|_| invalid_track_id())?;
        if response.data.is_empty() {
            return Ok(None);
        }
        let resource = response
            .data
            .into_iter()
            .find(|resource| resource.id == expected_id)
            .ok_or_else(|| {
                ProviderError::InvalidResponse("网易云自建API返回的歌曲ID与请求不一致".to_string())
            })?;
        if purpose == ResolvePurpose::Preview && has_trial_info(resource.free_trial_info.as_ref()) {
            return Ok(None);
        }
        let resource_url = resource.url.as_deref().unwrap_or_default().trim();
        if resource_url.is_empty() {
            return Ok(None);
        }
        let usable = is_usable_resource(
            resource_url,
            Some(u64::from(resource.br)),
            resource.format.as_deref(),
            purpose,
        )?;
        Ok(usable.then(|| resource_url.to_owned()))
    }

    async fn resolve_extended(
        &self,
        track_id: &str,
        purpose: ResolvePurpose,
    ) -> Result<String, ProviderError> {
        let url = build_extended_resolve_url(&self.extended_resolve_url, track_id, purpose);

        // 扩展解析服务是第三方地址；这里只发送通用 User-Agent，不发送账号 Cookie。
        let response = self
            .client
            .get(url)
            .header("User-Agent", USER_AGENT)
            .send()
            .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::InvalidResponse(extended_http_status_error(
                status,
            )));
        }
        let body =
            read_limited_response(response, "网易云扩展解析接口", MAX_EXTENDED_RESPONSE_BYTES)
                .await?;
        let response =
            serde_json::from_slice::<ExtendedResolveResponse>(&body).map_err(|error| {
                ProviderError::InvalidResponse(format!(
                    "网易云扩展解析接口没有返回有效JSON: {error}"
                ))
            })?;

        if response.size == Some(0) {
            return Err(ProviderError::InvalidResponse(
                "网易云扩展解析接口返回的资源大小为0".to_string(),
            ));
        }
        let resource_url = response.url.as_deref().unwrap_or_default().trim();
        if resource_url.is_empty() {
            let detail = response
                .message
                .as_deref()
                .map(str::trim)
                .filter(|message| !message.is_empty())
                .unwrap_or("没有错误详情");
            return Err(ProviderError::InvalidResponse(format!(
                "网易云扩展解析接口返回了空地址: {detail}"
            )));
        }

        if !is_usable_resource(
            resource_url,
            response.br,
            response.format.as_deref(),
            purpose,
        )? {
            return Err(ProviderError::InvalidResponse(
                "网易云扩展解析没有返回FLAC资源".to_string(),
            ));
        }
        Ok(resource_url.to_string())
    }
}

#[async_trait]
impl Provider for NeteaseProvider {
    fn id(&self) -> &'static str {
        "netease"
    }

    async fn search(
        &self,
        query: &str,
        page: i64,
        limit: i64,
    ) -> Result<MusicResult, ProviderError> {
        if query.trim().is_empty() {
            return Err(ProviderError::InvalidArgument(
                "搜索关键词不能为空".to_string(),
            ));
        }
        if page <= 0 || limit <= 0 {
            return Err(ProviderError::InvalidArgument(
                "page和limit必须大于等于1".to_string(),
            ));
        }
        let offset = (page - 1)
            .checked_mul(limit)
            .ok_or_else(|| ProviderError::InvalidArgument("搜索偏移量溢出".to_string()))?;
        let limit_string = limit.to_string();
        let offset_string = offset.to_string();
        let payload: SearchResponse = self
            .get_api(
                "cloudsearch",
                &[
                    ("keywords", query),
                    ("limit", &limit_string),
                    ("type", "1"),
                    ("offset", &offset_string),
                ],
            )
            .await?;
        ensure_api_success(payload.code, "搜索")?;
        let result = payload.result.ok_or_else(|| {
            ProviderError::InvalidResponse("网易云搜索响应缺少result".to_string())
        })?;
        let SearchData { total, songs } = result;

        let tracks = songs.into_iter().map(into_search_track).collect();

        Ok(MusicResult {
            provider: self.id().to_string(),
            query: query.to_string(),
            page,
            limit,
            total,
            tracks,
        })
    }

    async fn resolve(
        &self,
        track_id: &str,
        purpose: ResolvePurpose,
    ) -> Result<ResolvedResource, ProviderError> {
        let track_id = validate_track_id(track_id)?;
        let direct_url = self
            .resolve_from_api(track_id, purpose)
            .await
            .unwrap_or_else(|error| {
                tracing::debug!(track_id, %error, "网易云自建API解析失败，尝试扩展解析");
                None
            });
        let resource_url = match direct_url {
            Some(url) => url,
            None => self.resolve_extended(track_id, purpose).await?,
        };
        Ok(ResolvedResource {
            url: resource_url,
            headers: HashMap::from([
                ("User-Agent".to_string(), USER_AGENT.to_string()),
                ("Referer".to_string(), "https://music.163.com/".to_string()),
            ]),
        })
    }

    async fn lyrics(&self, track_id: &str) -> Result<String, ProviderError> {
        let track_id = validate_track_id(track_id)?;
        let payload: LyricResponse = self.get_api("lyric", &[("id", track_id)]).await?;
        ensure_api_success(payload.code, "歌词")?;
        Ok(payload
            .lrc
            .map(|lyrics| lyrics.lyric.trim().to_string())
            .unwrap_or_default())
    }
}

fn validate_track_id(track_id: &str) -> Result<&str, ProviderError> {
    let track_id = track_id.trim();
    if track_id.is_empty() || !track_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_track_id());
    }
    Ok(track_id)
}

fn invalid_track_id() -> ProviderError {
    ProviderError::InvalidArgument("网易云歌曲ID必须是十进制整数".to_string())
}

fn ensure_api_success(code: i32, operation: &str) -> Result<(), ProviderError> {
    if matches!(code, 0 | 200) {
        Ok(())
    } else {
        Err(ProviderError::InvalidResponse(format!(
            "网易云{operation}接口返回业务状态码{code}"
        )))
    }
}

fn extended_http_status_error(status: StatusCode) -> String {
    match status {
        StatusCode::TOO_MANY_REQUESTS => "网易云扩展解析触发GD接口频率限制（HTTP 429）".to_string(),
        StatusCode::SERVICE_UNAVAILABLE => "网易云扩展解析服务暂时不可用（HTTP 503）".to_string(),
        _ => format!("网易云扩展解析接口返回HTTP状态{status}"),
    }
}

fn flexible_optional_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => None,
        Some(Value::Number(value)) => value.as_u64(),
        Some(Value::String(value)) => value.trim().parse().ok(),
        Some(_) => None,
    })
}

fn flexible_optional_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(value),
        Some(Value::Number(value)) => Some(value.to_string()),
        Some(_) => None,
    })
}

fn has_trial_info(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::String(value))
            if value.trim().is_empty() || value.trim().eq_ignore_ascii_case("null") =>
        {
            false
        }
        Some(_) => true,
    }
}

fn into_search_track(track: Track) -> SearchTrack {
    let date = format_publish_time(track.publish_time);
    let disc_number = track
        .cd
        .as_deref()
        .filter(|value| valid_disc_number(value))
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let track_number = if track.no > 0 {
        track.no.to_string()
    } else {
        String::new()
    };
    let artists = track
        .artists
        .into_iter()
        .map(|artist| artist.name.trim().to_string())
        .filter(|artist| !artist.is_empty())
        .collect::<Vec<_>>();
    let album_artist = artists.first().cloned().unwrap_or_default();

    SearchTrack {
        id: track.id.to_string(),
        provider: "netease".to_string(),
        name: track.name,
        artists,
        album: track.album.name,
        album_artist,
        date,
        cover_url: normalize_cover_url(&track.album.picture_url),
        track_number,
        disc_number,
    }
}

fn valid_disc_number(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !value.eq_ignore_ascii_case("null")
}

fn format_publish_time(timestamp_ms: Option<i64>) -> String {
    let Some(timestamp_ms) = timestamp_ms.filter(|value| *value > 0) else {
        return String::new();
    };
    let china_standard_time =
        UtcOffset::from_hms(8, 0, 0).expect("中国标准时间的UTC偏移量必须有效");
    OffsetDateTime::from_unix_timestamp(timestamp_ms.div_euclid(1000))
        .map(|timestamp| timestamp.to_offset(china_standard_time).date().to_string())
        .unwrap_or_default()
}

fn normalize_cover_url(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix("http://")
        .map(|rest| format!("https://{rest}"))
        .unwrap_or_else(|| value.to_string())
}

fn build_extended_resolve_url(base: &Url, track_id: &str, purpose: ResolvePurpose) -> Url {
    let mut url = base.clone();
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in base.query_pairs() {
        if !matches!(key.as_ref(), "types" | "source" | "id" | "br") {
            serializer.append_pair(&key, &value);
        }
    }
    serializer.append_pair("types", "url");
    serializer.append_pair("source", "netease");
    serializer.append_pair("id", track_id);
    serializer.append_pair(
        "br",
        match purpose {
            ResolvePurpose::Preview => "320",
            ResolvePurpose::Download => "999",
        },
    );
    url.set_query(Some(&serializer.finish()));
    url
}

fn is_usable_resource(
    value: &str,
    bitrate: Option<u64>,
    format: Option<&str>,
    purpose: ResolvePurpose,
) -> Result<bool, ProviderError> {
    let url = Url::parse(value)
        .map_err(|_| ProviderError::InvalidResponse("网易云解析返回了无效资源地址".to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ProviderError::InvalidResponse(
            "网易云资源地址只允许HTTP或HTTPS".to_string(),
        ));
    }
    Ok(purpose == ResolvePurpose::Preview || is_lossless_resource(&url, bitrate, format))
}

fn is_lossless_resource(url: &Url, bitrate: Option<u64>, format: Option<&str>) -> bool {
    let path = url.path().to_ascii_lowercase();
    if [".mp3", ".m4a", ".aac", ".ogg", ".opus", ".wav"]
        .iter()
        .any(|extension| path.ends_with(extension))
    {
        return false;
    }

    if let Some(format) = format.map(str::trim).filter(|format| !format.is_empty()) {
        return format.eq_ignore_ascii_case("flac");
    }
    if path.ends_with(".flac") {
        return true;
    }

    bitrate.is_some_and(|bitrate| (bitrate > 320 && bitrate < 10_000) || bitrate > 320_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolves_main_resource_or_falls_back_to_the_requested_quality() {
        use axum::{Json, Router, extract::Query, response::IntoResponse, routing::get};
        use serde_json::json;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use tokio::net::TcpListener;

        let fallback_calls = Arc::new(AtomicUsize::new(0));
        let calls = Arc::clone(&fallback_calls);
        let app = Router::new()
            .route(
                "/api/song/url",
                get(|Query(params): Query<HashMap<String, String>>| async move {
                    assert_eq!(params["br"], "320000");
                    match params["id"].as_str() {
                        "1" => Json(json!({"code": 200, "data": [{
                            "id": 1, "url": "https://example.com/main.mp3", "freeTrialInfo": null
                        }]})).into_response(),
                        "2" => Json(json!({"code": 200, "data": [{
                            "id": 2, "url": "https://example.com/trial.mp3", "freeTrialInfo": {"end": 30}
                        }]})).into_response(),
                        "3" => StatusCode::BAD_GATEWAY.into_response(),
                        id => panic!("unexpected track ID {id}"),
                    }
                }),
            )
            .route(
                "/api/song/url/v1",
                get(|Query(params): Query<HashMap<String, String>>| async move {
                    assert_eq!(params["level"], "lossless");
                    Json(json!({"code": 200, "data": [{
                        "id": params["id"].parse::<i64>().unwrap(),
                        "url": "https://example.com/main.mp3",
                        "type": "mp3"
                    }]}))
                }),
            )
            .route(
                "/fallback",
                get(move |Query(params): Query<HashMap<String, String>>| {
                    let calls = Arc::clone(&calls);
                    async move {
                        calls.fetch_add(1, Ordering::Relaxed);
                        assert_eq!(params["source"], "netease");
                        let id = params["id"].as_str();
                        let (br, url, format) = match id {
                            "2" | "3" => ("320", "https://example.com/fallback.mp3", "mp3"),
                            "4" => ("999", "https://example.com/fallback.flac", "flac"),
                            "5" => ("999", "https://example.com/fallback.mp3", "mp3"),
                            _ => panic!("unexpected fallback for track ID {id}"),
                        };
                        assert_eq!(params["br"], br);
                        Json(json!({"url": url, "type": format}))
                    }
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let provider = NeteaseProvider::new(
            reqwest::Client::builder().no_proxy().build().unwrap(),
            &format!("{origin}/api"),
            &format!("{origin}/fallback?br=wrong"),
        )
        .unwrap();

        let preview = provider
            .resolve("1", ResolvePurpose::Preview)
            .await
            .unwrap();
        assert_eq!(preview.url, "https://example.com/main.mp3");
        assert_eq!(fallback_calls.load(Ordering::Relaxed), 0);

        for id in ["2", "3"] {
            let preview = provider.resolve(id, ResolvePurpose::Preview).await.unwrap();
            assert_eq!(preview.url, "https://example.com/fallback.mp3");
        }
        let download = provider
            .resolve("4", ResolvePurpose::Download)
            .await
            .unwrap();
        assert_eq!(download.url, "https://example.com/fallback.flac");
        assert!(matches!(
            provider.resolve("5", ResolvePurpose::Download).await,
            Err(ProviderError::InvalidResponse(message)) if message.contains("没有返回FLAC")
        ));
        assert_eq!(fallback_calls.load(Ordering::Relaxed), 4);
        server.abort();
    }

    #[test]
    fn parses_complete_cloudsearch_metadata() {
        let response: SearchResponse = serde_json::from_str(
            r#"{
                "code":200,
                "result":{
                    "songCount":1,
                    "songs":[{
                        "id":347230,
                        "name":"歌曲标题",
                        "ar":[{"name":"歌曲歌手"}],
                        "al":{
                            "id":321,
                            "name":"歌曲专辑",
                            "picUrl":"http://example.com/cover.jpg"
                        },
                        "publishTime":946684800000,
                        "no":3,
                        "cd":"1/2"
                    }]
                }
            }"#,
        )
        .unwrap();

        let track = into_search_track(response.result.unwrap().songs.pop().unwrap());

        assert_eq!(track.name, "歌曲标题");
        assert_eq!(track.artists, ["歌曲歌手"]);
        assert_eq!(track.album, "歌曲专辑");
        assert_eq!(track.date, "2000-01-01");
        assert_eq!(track.cover_url, "https://example.com/cover.jpg");
        assert_eq!(track.track_number, "3");
        assert_eq!(track.disc_number, "1/2");
    }
}
