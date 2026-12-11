use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    time::Duration,
};

use crate::domain::music::{MusicResult, Track as SearchTrack};
use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use moka::future::Cache;
use reqwest::header;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    domain::error::ProviderError,
    domain::music::provider::{
        Provider, ResolvePurpose, ResolvedResource, USER_AGENT, decode_json_response, parse_api_url,
    },
};

const PROVIDER_ID: &str = "kuwo";
const COVER_BASE_URL: &str = "https://img3.kuwo.cn/star/albumcover/500/";
const ALBUM_INFO_CONCURRENCY: usize = 6;
const MAX_ALBUM_INFO_PER_SEARCH: usize = 30;
const ALBUM_CACHE_CAPACITY: u64 = 1024;
const ALBUM_INFO_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const ALBUM_CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);

pub struct KuwoProvider {
    client: reqwest::Client,
    search_url: reqwest::Url,                  // 搜索接口地址, 也用来查专辑
    resolve_url: reqwest::Url,                 // 根据歌曲ID获取音频地址的接口
    lyric_url: reqwest::Url,                   // 歌词接口地址
    album_cache: Cache<String, AlbumMetadata>, // 专辑ID -> 专辑资料
}

#[derive(Debug, Clone, Default)]
struct AlbumMetadata {
    date: String,
    artist: String,
    tracks: HashMap<String, AlbumTrackMetadata>,
}

#[derive(Debug, Clone, Default)]
struct AlbumTrackMetadata {
    date: String,
    track_number: String,
}

impl KuwoProvider {
    pub fn new(
        client: reqwest::Client,
        search_url: &str,
        resolve_url: &str,
        lyric_url: &str,
    ) -> Result<Self, ProviderError> {
        let album_cache = Cache::builder()
            .max_capacity(ALBUM_CACHE_CAPACITY)
            .time_to_live(ALBUM_CACHE_TTL)
            .build();

        Ok(Self {
            client,
            search_url: parse_api_url(search_url, "酷我搜索API")?,
            resolve_url: parse_api_url(resolve_url, "酷我解析API")?,
            lyric_url: parse_api_url(lyric_url, "酷我歌词API")?,
            album_cache,
        })
    }

    async fn get_json<T: DeserializeOwned>(&self, url: reqwest::Url) -> Result<T, ProviderError> {
        let resp = self
            .client
            .get(url)
            .header(header::USER_AGENT, USER_AGENT) // 设置客户端标识
            .header(header::REFERER, "https://www.kuwo.cn/") // 设置来源头
            .send() // 发送请求
            .await? // 等待响应
            .error_for_status()?; // 出错提前返回

        decode_json_response(resp, "酷我API").await
    }

    // 发请求查专辑, 获取发布时间、专辑艺人和曲目序号
    async fn fetch_album_info(&self, album_id: &str) -> Result<AlbumMetadata, ProviderError> {
        let mut url = self.search_url.clone();
        {
            let mut params = url.query_pairs_mut();
            params
                .append_pair("pn", "0") // 页码
                .append_pair("rn", "100") // 上限
                .append_pair("albumid", album_id) // 专辑ID
                .append_pair("stype", "albuminfo") // 类型: 查专辑
                .append_pair("showall", "1")
                .append_pair("pcjson", "1")
                .append_pair("encoding", "utf8");
        }

        let info = self.get_json(url).await?;
        Ok(album_metadata(info))
    }

    // 查询专辑信息, 优先返回缓存
    async fn album_info(&self, album_id: &str) -> AlbumMetadata {
        // 同一专辑的并发请求共用一次获取，失败时使用搜索结果并允许下次重试。
        self.album_cache
            .try_get_with_by_ref(album_id, async {
                // 没有缓存就查询, 并保存结果
                tokio::time::timeout(ALBUM_INFO_REQUEST_TIMEOUT, self.fetch_album_info(album_id))
                    .await
                    .map_err(|_| ProviderError::InvalidResponse("获取专辑信息超时".into()))?
            })
            .await
            .unwrap_or_else(|error| {
                tracing::debug!(album_id, %error, "获取专辑信息失败，暂时使用搜索结果元数据");
                // 没有查到, 返回空专辑信息
                AlbumMetadata::default()
            })
    }

    async fn search_albums(&self, tracks: &[Track]) -> HashMap<String, AlbumMetadata> {
        let mut seen_album_ids = HashSet::new();
        let album_ids = tracks
            .iter()
            .map(|track| track.album_id.trim())
            .filter(|&id| !id.is_empty() && id != "0" && seen_album_ids.insert(id))
            .take(MAX_ALBUM_INFO_PER_SEARCH)
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();

        stream::iter(album_ids)
            .map(|id| async move {
                let info = self.album_info(&id).await;
                (id, info)
            })
            .buffer_unordered(ALBUM_INFO_CONCURRENCY)
            .collect()
            .await
    }
}

#[async_trait]
impl Provider for KuwoProvider {
    fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    async fn search(
        &self,
        query: &str,
        page: i64,
        limit: i64,
    ) -> Result<MusicResult, ProviderError> {
        if page <= 0 {
            return Err(ProviderError::InvalidArgument(
                "page必须大于等于1".to_string(),
            ));
        }
        if limit <= 0 {
            return Err(ProviderError::InvalidArgument(
                "limit必须大于等于1".to_string(),
            ));
        }

        let mut url = self.search_url.clone();
        {
            let mut params = url.query_pairs_mut();
            params
                .append_pair("client", "kt")
                .append_pair("encoding", "utf8")
                .append_pair("rformat", "json")
                .append_pair("mobi", "1")
                .append_pair("vipver", "1")
                .append_pair("pn", &(page - 1).to_string())
                .append_pair("rn", &limit.to_string())
                .append_pair("correct", "1")
                .append_pair("all", query)
                .append_pair("ft", "music");
        }

        let SearchResponse { total, abs_list } = self.get_json(url).await?;
        let albums = self.search_albums(&abs_list).await;
        let tracks = abs_list
            .into_iter()
            .map(|track| {
                let album = albums.get(track.album_id.trim());
                into_search_track(track, album)
            })
            .collect();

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
        let quality_id = match purpose {
            ResolvePurpose::Preview => "320kmp3",
            ResolvePurpose::Download => "2000kflac",
        };
        let mut url = self.resolve_url.clone();
        {
            let mut params = url.query_pairs_mut();
            params
                .append_pair("f", "web")
                .append_pair("user", "0")
                .append_pair("source", "kwplayer_ar_5.0.0.0_B_jiakong_vh.apk")
                .append_pair("type", "convert_url_with_sign")
                .append_pair("rid", track_id) // 歌曲ID
                .append_pair("br", quality_id); // 音质
        }

        let resp = self.get_json::<ResolvedResponse>(url).await?;
        if resp.data.url.is_empty() {
            return Err(ProviderError::InvalidResponse(
                "资源下载url为空".to_string(),
            ));
        }

        Ok(ResolvedResource {
            url: resp.data.url,
            headers: HashMap::from([(header::USER_AGENT.to_string(), USER_AGENT.to_string())]),
        })
    }

    async fn lyrics(&self, track_id: &str) -> Result<String, ProviderError> {
        let mut url = self.lyric_url.clone();
        {
            let mut params = url.query_pairs_mut();
            params.append_pair("musicId", track_id);
        }

        let resp = self.get_json::<LyricResponse>(url).await?;

        let mut lyrics = String::new();
        for line in resp.data.lines {
            let seconds = match line.time.parse::<f64>() {
                Ok(v) if v >= 0.0 => v,
                _ => continue,
            };

            let hundredths = (seconds * 100.0).round() as i64;
            let _ = writeln!(
                &mut lyrics,
                "[{:02}:{:02}.{:02}]{}",
                hundredths / 6000,
                hundredths / 100 % 60,
                hundredths % 100,
                line.text,
            );
        }

        Ok(lyrics.trim().to_string())
    }
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(rename = "TOTAL", deserialize_with = "flexible_int")]
    total: usize,
    #[serde(rename = "abslist")]
    abs_list: Vec<Track>,
}

#[derive(Debug, Deserialize)]
struct ResolvedResponse {
    data: ResolveData,
}

#[derive(Debug, Deserialize)]
struct ResolveData {
    url: String,
}

#[derive(Debug, Deserialize)]
struct LyricResponse {
    data: Lines,
}

#[derive(Debug, Deserialize)]
struct Lines {
    #[serde(rename = "lrclist")]
    lines: Vec<Line>,
}

#[derive(Debug, Deserialize)]
struct Line {
    #[serde(rename = "lineLyric")]
    text: String,
    time: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Track {
    #[serde(rename = "ALBUM")]
    album: String,
    #[serde(rename = "AARTIST")]
    album_artist: String,
    #[serde(rename = "ALBUMID")]
    album_id: String,
    #[serde(rename = "ARTIST")]
    artist: String,
    #[serde(rename = "MUSICRID")]
    music_rid: String,
    #[serde(rename = "NAME")]
    name: String,
    #[serde(rename = "web_albumpic_short")]
    album_picture: String,
}

#[derive(Debug, Deserialize)]
struct AlbumInfo {
    #[serde(default, rename = "pub")]
    date: String,
    #[serde(default, rename = "artist")]
    artist: String,
    #[serde(default, rename = "musiclist")]
    music_list: Vec<AlbumTrack>,
}

#[derive(Debug, Deserialize)]
struct AlbumTrack {
    #[serde(default, deserialize_with = "flexible_string")]
    id: String,
    #[serde(default, rename = "musicrid", deserialize_with = "flexible_string")]
    music_rid: String,
    #[serde(default, rename = "MUSICRID", deserialize_with = "flexible_string")]
    legacy_music_rid: String,
    #[serde(default, deserialize_with = "flexible_string")]
    track: String,
    #[serde(default, rename = "releasedate", deserialize_with = "flexible_string")]
    release_date: String,
}

impl AlbumTrack {
    fn id(&self) -> &str {
        [&self.id, &self.music_rid, &self.legacy_music_rid]
            .into_iter()
            .map(|value| value.trim())
            .find(|value| !value.is_empty())
            .unwrap_or_default()
    }
}

fn album_metadata(info: AlbumInfo) -> AlbumMetadata {
    let mut tracks = HashMap::new();
    for track in info.music_list {
        let id = track.id().trim_start_matches("MUSIC_");
        if id.is_empty() {
            continue;
        }

        tracks.insert(
            id.to_string(),
            AlbumTrackMetadata {
                date: track.release_date.trim().to_string(),
                track_number: track.track.trim().to_string(),
            },
        );
    }
    AlbumMetadata {
        date: info.date.trim().to_string(),
        artist: info.artist.trim().to_string(),
        tracks,
    }
}

fn flexible_int<'d, D>(deserializer: D) -> Result<usize, D::Error>
where
    D: Deserializer<'d>,
{
    let value = Value::deserialize(deserializer)?;
    let result = match value {
        Value::Number(num) => num.as_f64().unwrap_or(0.0) as usize,
        Value::String(s) => s.parse::<usize>().unwrap_or(0),
        _ => 0,
    };

    Ok(result)
}

fn flexible_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(match value {
        Value::String(value) => value,
        Value::Number(value) => value.to_string(),
        _ => String::new(),
    })
}

fn into_search_track(track: Track, album: Option<&AlbumMetadata>) -> SearchTrack {
    let id = track.music_rid.trim_start_matches("MUSIC_");
    let mut date = String::new();
    let mut album_artist = track.album_artist;
    let mut track_number = String::new();

    if let Some(album) = album {
        date.clone_from(&album.date);
        if !album.artist.is_empty() {
            album_artist.clone_from(&album.artist);
        }
        if let Some(metadata) = album.tracks.get(id) {
            if !metadata.date.is_empty() {
                date.clone_from(&metadata.date);
            }
            track_number.clone_from(&metadata.track_number);
        }
    }

    SearchTrack {
        id: id.to_owned(),
        provider: PROVIDER_ID.to_owned(),
        name: track.name,
        artists: split_non_empty(&track.artist, "&"),
        album: track.album,
        album_artist,
        date,
        cover_url: cover_url(&track.album_picture),
        track_number,
        // 酷我 albuminfo 不提供碟号，多碟专辑的 track 也是连续编号。
        disc_number: String::new(),
    }
}

fn split_non_empty(value: &str, separator: &str) -> Vec<String> {
    value
        .split(separator)
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
        .collect()
}

fn cover_url(path: &str) -> String {
    let mut p = path.trim();
    if p.is_empty() {
        return String::new();
    }

    if p.starts_with("http://") || p.starts_with("https://") {
        return p.to_string();
    }

    p = p.strip_prefix('/').unwrap_or(p);
    p = p.strip_prefix("120/").unwrap_or(p);

    format!("{}{}", COVER_BASE_URL, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn coalesces_album_requests_and_only_caches_success() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        use axum::{Json, Router, response::IntoResponse, routing::get};
        use tokio::net::TcpListener;

        let hits = Arc::new(AtomicUsize::new(0));
        let handler_hits = Arc::clone(&hits);
        let app = Router::new().route(
            "/",
            get(move || {
                let hits = Arc::clone(&handler_hits);
                async move {
                    if hits.fetch_add(1, Ordering::Relaxed) == 0 {
                        return reqwest::StatusCode::BAD_GATEWAY.into_response();
                    }
                    Json(serde_json::json!({ "pub": "1993-05-01" })).into_response()
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let provider = KuwoProvider::new(client, &url, &url, &url).unwrap();

        assert!(provider.album_info("123").await.date.is_empty());
        let (first, second) = tokio::join!(provider.album_info("123"), provider.album_info("123"));
        assert_eq!(first.date, "1993-05-01");
        assert_eq!(second.date, first.date);
        assert_eq!(provider.album_info("123").await.date, first.date);
        assert_eq!(hits.load(Ordering::Relaxed), 2);
        server.abort();
    }

    #[test]
    fn parses_real_album_track_shape_and_metadata_fallbacks() {
        let info: AlbumInfo = serde_json::from_str(
            r#"{
                "pub":"1993-05-01",
                "artist":"Beyond",
                "musiclist":[
                    {
                        "id":"5886682",
                        "musicrid":"5886682",
                        "track":"6",
                        "releasedate":"1993-05-14"
                    },
                    {
                        "musicrid":"MUSIC_123",
                        "MUSICRID":"MUSIC_ignored",
                        "track":7,
                        "releasedate":"1993-05-15"
                    }
                ],
                "tag":[
                    {"type":"Genre","cat1":"流行Pop","cat2":"流行摇滚Pop Rock"},
                    {"type":"Genre","cat1":"摇滚Rock","cat2":""},
                    {"type":"Language","cat1":"粤语","cat2":""}
                ]
            }"#,
        )
        .unwrap();

        let metadata = album_metadata(info);
        assert_eq!(metadata.date, "1993-05-01");
        assert_eq!(metadata.artist, "Beyond");
        assert_eq!(metadata.tracks["5886682"].track_number, "6");
        assert_eq!(metadata.tracks["5886682"].date, "1993-05-14");
        assert_eq!(metadata.tracks["123"].track_number, "7");
        assert_eq!(metadata.tracks["123"].date, "1993-05-15");

        let track_json = r#"{
            "MUSICRID":"MUSIC_5886682",
            "NAME":"歌曲标题",
            "ARTIST":"Beyond & 客串歌手",
            "ALBUM":"专辑标题",
            "ALBUMID":"123",
            "AARTIST":"搜索结果中的专辑艺人",
            "web_albumpic_short":"/120/cover.jpg"
        }"#;
        let track = into_search_track(serde_json::from_str(track_json).unwrap(), Some(&metadata));
        assert_eq!(track.id, "5886682");
        assert_eq!(track.artists, ["Beyond", "客串歌手"]);
        assert_eq!(track.album_artist, "Beyond");
        assert_eq!(track.date, "1993-05-14");
        assert_eq!(track.track_number, "6");
        assert_eq!(track.cover_url, format!("{COVER_BASE_URL}cover.jpg"));

        let fallback = into_search_track(serde_json::from_str(track_json).unwrap(), None);
        assert_eq!(fallback.album_artist, "搜索结果中的专辑艺人");
        assert!(fallback.date.is_empty());
        assert!(fallback.track_number.is_empty());
    }
}
