use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    time::Duration,
};

use crate::domain::music::Metadata;
use futures_util::StreamExt;
use lofty::{
    config::{ParseOptions, WriteOptions},
    file::AudioFile,
    flac::FlacFile,
    ogg::{OggPictureStorage, tag::VorbisComments},
    picture::{MimeType, Picture, PictureInformation, PictureType},
};
use reqwest::Url;

use crate::{
    domain::error::TagError,
    domain::net::{NetError, PublicDnsResolver, public_redirect_policy, validate_public_url},
};

// 封面下载上限。内嵌封面通常只有几百 KB，4MB 足以容纳高分辨率图片。
// 这个值同时决定单个打标签任务的瞬时内存峰值，调大要按并发数重新估算。
const MAX_COVER_BYTES: usize = 4 * 1024 * 1024;
// 封面缓冲区的起始容量。
const INITIAL_COVER_CAPACITY: usize = 64 * 1024;

pub struct Embedder {
    client: reqwest::Client,
    dns_timeout: Duration,
}

enum CoverUpdate {
    Preserve,
    Remove,
    Replace(Vec<u8>),
}

#[derive(Debug, Clone, Default)]
pub struct FlacInfo {
    pub title: String,
    pub artists: Vec<String>,
}

impl Embedder {
    pub fn new(timeout: Duration) -> Result<Self, reqwest::Error> {
        let dns_timeout = timeout.min(Duration::from_secs(10));
        // 封面地址来自客户端元数据。禁用系统代理，并在真正建立连接的 DNS
        // 解析器中只返回公网地址，避免 DNS 重绑定绕过预检查。
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .read_timeout(timeout)
            .redirect(public_redirect_policy())
            .no_proxy()
            .dns_resolver(PublicDnsResolver::new(timeout))
            .build()?;
        Ok(Self {
            client,
            dns_timeout,
        })
    }

    pub async fn embed_flac(
        &self,
        path: impl AsRef<Path>,
        metadata: Metadata,
        lyrics: String,
    ) -> Result<(), TagError> {
        let cover_update = match self.fetch_cover(&metadata.cover_url).await {
            Ok(Some(data)) => CoverUpdate::Replace(data),
            Ok(None) => CoverUpdate::Remove,
            Err(error) => {
                // 封面属于可选增强信息。获取失败时保留音频已有封面，继续写文字标签。
                tracing::warn!(%error, "获取封面失败，保留原有封面继续写标签");
                CoverUpdate::Preserve
            }
        };
        let path = path.as_ref().to_owned();

        // FLAC 解析和文件重写是同步阻塞操作，不能直接占用 Tokio worker。
        tokio::task::spawn_blocking(move || {
            Self::write_flac_tags(&path, metadata, lyrics, cover_update)
        })
        .await?
    }

    fn write_flac_tags(
        path: &Path,
        metadata: Metadata,
        lyrics: String,
        cover_update: CoverUpdate,
    ) -> Result<(), TagError> {
        let mut reader = BufReader::new(File::open(path)?);
        // 这里只读取文件开头的元数据链。关闭音频属性计算可以避免为时长、码率等
        // 信息继续扫描音频帧；封面仍需读取，以便保留非正面封面的原有图片。
        let options = ParseOptions::new()
            .read_properties(false)
            .read_cover_art(true);
        let mut flac = FlacFile::read_from(&mut reader, options)?;
        let mut tag = flac.remove_vorbis_comments().unwrap_or_default();

        Self::set_tag_field(&mut tag, "TITLE", &metadata.name);
        Self::set_artists(&mut tag, &metadata.artists);
        Self::set_tag_field(&mut tag, "ALBUM", &metadata.album);
        Self::set_tag_field(&mut tag, "LYRICS", &lyrics);
        Self::set_tag_field(&mut tag, "ALBUMARTIST", &metadata.album_artist);
        Self::set_date_fields(&mut tag, &metadata.date);
        Self::set_tag_field(&mut tag, "TRACKNUMBER", &metadata.track_number);
        Self::set_tag_field(&mut tag, "DISCNUMBER", &metadata.disc_number);

        // 封面可能存于 Vorbis Comments 或原生 PICTURE 块，Lofty 保存时会合并两处图片。
        match cover_update {
            CoverUpdate::Preserve => {}
            CoverUpdate::Remove => {
                tag.remove_picture_type(PictureType::CoverFront);
                flac.remove_picture_type(PictureType::CoverFront);
            }
            CoverUpdate::Replace(data) => match front_cover(data) {
                Ok((picture, info)) => {
                    tag.remove_picture_type(PictureType::CoverFront);
                    flac.remove_picture_type(PictureType::CoverFront);
                    flac.insert_picture(picture, Some(info))
                        .map_err(|_| TagError::UnsupportedCoverFormat)?;
                }
                Err(error) => {
                    // 图片内容损坏或格式不支持时同样降级，并保留音频原有封面。
                    tracing::warn!(%error, "解析封面失败，保留原有封面继续写标签");
                }
            },
        }

        flac.set_vorbis_comments(tag);
        // 仅从内存中移除 ID3v2，避免 Lofty 重写磁盘上的原始前缀。
        flac.remove_id3v2();

        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let staging = tempfile::Builder::new()
            .prefix(".tagging-")
            .tempdir_in(parent)?;
        let staged_path = staging.path().join("audio.flac");
        let mut staged = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&staged_path)?;

        // 先在副本上写入，直到替换成功前都可以重试原文件。
        let mut source = reader.into_inner();
        let permissions = source.metadata()?.permissions();
        source.rewind()?;
        io::copy(&mut source, &mut staged)?;
        seek_to_flac_for_probe(&mut staged)?;
        flac.save_to(&mut staged, WriteOptions::new().parse_options(options))?;
        staged.set_permissions(permissions)?;
        staged.sync_all()?;
        drop(staged);
        drop(source);
        fs::rename(&staged_path, path)?;
        Ok(())
    }

    fn set_tag_field(tag: &mut VorbisComments, key: &str, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            tag.remove(key).for_each(drop);
        } else {
            tag.insert(key.to_string(), value.to_string());
        }
    }

    fn set_artists(tag: &mut VorbisComments, artists: &[String]) {
        tag.remove("ARTIST").for_each(drop);

        for artist in artists {
            let artist = artist.trim();
            if artist.is_empty() {
                continue;
            }

            tag.push("ARTIST".to_string(), artist.to_string());
        }
    }

    fn set_date_fields(tag: &mut VorbisComments, date: &str) {
        Self::set_tag_field(tag, "DATE", date);
        Self::set_tag_field(tag, "YEAR", release_year(date).unwrap_or_default());
    }

    async fn fetch_cover(&self, cover_url: &str) -> Result<Option<Vec<u8>>, TagError> {
        let cover_url = cover_url.trim();
        if cover_url.is_empty() {
            return Ok(None);
        }

        let url = Url::parse(cover_url).map_err(|_| TagError::InvalidCoverUrl)?;
        match self.fetch_cover_bytes(&url).await {
            Err(TagError::CoverTooLarge) => {
                let thumbnail = netease_cover_thumbnail(&url).ok_or(TagError::CoverTooLarge)?;
                self.fetch_cover_bytes(&thumbnail).await.map(Some)
            }
            result => result.map(Some),
        }
    }

    async fn fetch_cover_bytes(&self, url: &Url) -> Result<Vec<u8>, TagError> {
        validate_public_url(url, self.dns_timeout)
            .await
            .map_err(|error| match error {
                NetError::NotPublicAddress => TagError::InvalidCoverUrl,
                NetError::Resolve(error) => TagError::ResolveCoverHost(error),
            })?;

        let resp = self.client.get(url.as_str()).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(TagError::HttpStatus(status));
        }

        let content_length = resp.content_length();
        if content_length.is_some_and(|length| length > MAX_COVER_BYTES as u64) {
            return Err(TagError::CoverTooLarge);
        }

        // 起始容量固定，不按远端声明的 Content-Length 预分配：那个值由对端控制，
        // 会把单个任务的峰值直接顶到上限。正常封面只有几百 KB，扩容次数很少；
        // 响应超过上限时由下面的累计大小检查兜底截断。
        let mut data = Vec::with_capacity(INITIAL_COVER_CAPACITY);
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            if data.len() + chunk.len() > MAX_COVER_BYTES {
                return Err(TagError::CoverTooLarge);
            }
            data.extend_from_slice(&chunk);
        }
        if data.is_empty() {
            return Err(TagError::CoverEmpty);
        }

        Ok(data)
    }

    pub async fn read_flac_metadata(path: impl AsRef<Path>) -> Result<FlacInfo, TagError> {
        let path = path.as_ref().to_owned();
        tokio::task::spawn_blocking(move || Self::read_flac_metadata_blocking(&path)).await?
    }

    fn read_flac_metadata_blocking(path: &Path) -> Result<FlacInfo, TagError> {
        let mut reader = BufReader::new(File::open(path)?);
        // 曲库扫描只需要文字字段，不读取音频属性和封面，避免无意义的大对象分配。
        let options = ParseOptions::new()
            .read_properties(false)
            .read_cover_art(false);
        let flac = FlacFile::read_from(&mut reader, options)?;
        let mut info = FlacInfo::default();
        if let Some(tag) = flac.vorbis_comments() {
            if let Some(title) = tag.get("TITLE") {
                info.title = title.trim().to_string();
            }
            info.artists = artists_from_tag(tag);
        };

        Ok(info)
    }
}

fn netease_cover_thumbnail(url: &Url) -> Option<Url> {
    let host = url.domain()?;
    if host != "music.126.net" && !host.ends_with(".music.126.net") {
        return None;
    }

    let mut thumbnail = url.clone();
    thumbnail
        .query_pairs_mut()
        .clear()
        .extend_pairs(url.query_pairs().filter(|(key, _)| key != "param"))
        .append_pair("param", "500y500");
    (thumbnail != *url).then_some(thumbnail)
}

fn seek_to_flac_for_probe(file: &mut File) -> io::Result<()> {
    file.rewind()?;
    let mut header = [0; 10];
    file.read_exact(&mut header)?;
    // Lofty 0.26 的格式探测没有计入 ID3v2.4 footer。让探测从 fLaC 开始，
    // 写入器随后会自行回到文件开头并跳过整个 ID3v2 标签。
    let offset = match header {
        [b'I', b'D', b'3', 4, _, flags, size @ ..] if flags & 0x10 != 0 => {
            let body_len = size
                .into_iter()
                .fold(0_u64, |len, byte| (len << 7) | u64::from(byte));
            body_len + 20
        }
        _ => 0,
    };
    file.seek(SeekFrom::Start(offset))?;
    Ok(())
}

fn front_cover(data: Vec<u8>) -> Result<(Picture, PictureInformation), TagError> {
    // 根据图片签名识别实际格式，避免仅信任 HTTP Content-Type。
    // 只接受 FLAC 常用的 PNG/JPEG，签名规则与 lofty 内部一致。
    let mime_type = match data.first_chunk::<8>() {
        Some([0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) => MimeType::Png,
        Some([0xFF, 0xD8, ..]) => MimeType::Jpeg,
        _ => return Err(TagError::UnsupportedCoverFormat),
    };

    // 签名已经验证，直接把下载缓冲区交给 Picture，省去 from_reader 的数据复制。
    let picture = Picture::unchecked(data)
        .mime_type(mime_type)
        .pic_type(PictureType::CoverFront)
        .build();
    let information =
        PictureInformation::from_picture(&picture).map_err(|_| TagError::UnsupportedCoverFormat)?;
    Ok((picture, information))
}

fn artists_from_tag(tag: &VorbisComments) -> Vec<String> {
    tag.get_all("ARTIST")
        .map(str::trim)
        .filter(|artist| !artist.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn release_year(date: &str) -> Option<&str> {
    let date = date.trim();
    let year = date.get(..4)?;
    if !year.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if date.len() == 4
        || date
            .as_bytes()
            .get(4)
            .is_some_and(|separator| matches!(separator, b'-' | b'/' | b'.'))
    {
        Some(year)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::{cmp::Ordering, io::Cursor};

    use lofty::tag::TagExt;

    use super::*;

    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D,
    ];
    const APPLICATION: &[u8] = b"testapplication data";

    #[test]
    fn rewrites_tags_and_covers_without_changing_audio_or_other_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.flac");
        let audio: Vec<u8> = (0..(2 * 64 * 1024 + 17)).map(|i| (i % 251) as u8).collect();
        let mut original = b"ID3\x04\0\x10\0\0\0\0".to_vec();
        original.extend_from_slice(b"3DI\x04\0\x10\0\0\0\0");
        let prefix_len = original.len();
        original.extend(sample_flac(&audio));
        fs::write(&path, &original).unwrap();

        let replacement = [PNG, &[42]].concat();
        let old_front: &[&[u8]] = &[&[1], &[2]];
        let new_front: &[&[u8]] = &[&replacement];
        let metadata = sample_metadata();
        let long_lyrics = "lyrics ".repeat(300);
        let mut previous_len = original.len();
        for (cover, lyrics, front, size_change) in [
            (
                CoverUpdate::Preserve,
                long_lyrics.as_str(),
                old_front,
                Ordering::Greater,
            ),
            (
                CoverUpdate::Replace(vec![0]),
                long_lyrics.as_str(),
                old_front,
                Ordering::Equal,
            ),
            (
                CoverUpdate::Replace(replacement.clone()),
                "",
                new_front,
                Ordering::Less,
            ),
            (CoverUpdate::Remove, "", &[], Ordering::Less),
        ] {
            Embedder::write_flac_tags(&path, metadata.clone(), lyrics.to_owned(), cover).unwrap();

            let bytes = fs::read(&path).unwrap();
            assert_eq!(&bytes[..prefix_len], &original[..prefix_len]);
            assert!(bytes.ends_with(&audio));
            assert!(
                bytes
                    .windows(APPLICATION.len())
                    .any(|part| part == APPLICATION)
            );
            assert_eq!(bytes.len().cmp(&previous_len), size_change);
            previous_len = bytes.len();
            assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);

            let options = ParseOptions::new().read_properties(false);
            let flac = FlacFile::read_from(&mut Cursor::new(bytes), options).unwrap();
            let tag = flac.vorbis_comments().unwrap();
            assert_eq!(tag.vendor(), "original encoder");
            assert_eq!(tag.get("TITLE"), Some("new title"));
            assert_eq!(tag.get("CUSTOM"), Some("keep me"));
            assert_eq!(tag.get("DATE"), Some("2026-08-28"));
            assert_eq!(tag.get("YEAR"), Some("2026"));
            assert_eq!(
                tag.get("LYRICS"),
                (!lyrics.is_empty()).then_some(lyrics.trim())
            );
            assert_eq!(artists_from_tag(tag), ["artist one", "artist two"]);
            let pictures = |kind| {
                flac.pictures()
                    .iter()
                    .filter(|(pic, _)| pic.pic_type() == kind)
                    .map(|(pic, _)| pic.data())
                    .collect::<Vec<_>>()
            };
            assert_eq!(pictures(PictureType::CoverFront), front);
            assert_eq!(pictures(PictureType::CoverBack), [&[3]]);
            assert_eq!(pictures(PictureType::Leaflet), [&[4]]);
        }
    }

    #[test]
    fn failed_encoding_leaves_original_file_and_cleans_temporary_copy() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.flac");
        let original = sample_flac(b"audio");
        fs::write(&path, &original).unwrap();

        let lyrics = "x".repeat(1 << 24);
        let result =
            Embedder::write_flac_tags(&path, sample_metadata(), lyrics, CoverUpdate::Preserve);

        assert!(matches!(result, Err(TagError::Encoding(_))));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    fn sample_metadata() -> Metadata {
        Metadata {
            name: "new title".into(),
            artists: vec![" artist one ".into(), "artist two".into()],
            album: String::new(),
            album_artist: String::new(),
            date: "2026-08-28".into(),
            cover_url: String::new(),
            track_number: String::new(),
            disc_number: String::new(),
        }
    }

    fn sample_flac(audio: &[u8]) -> Vec<u8> {
        let picture = |kind, byte| {
            Picture::unchecked(vec![byte])
                .mime_type(MimeType::Png)
                .pic_type(kind)
                .build()
        };
        let info = PictureInformation::default();
        let mut tag = VorbisComments::new();
        tag.set_vendor("original encoder".into());
        tag.insert("TITLE".into(), "old".into());
        tag.insert("CUSTOM".into(), "keep me".into());
        tag.insert_picture(picture(PictureType::CoverFront, 1), Some(info))
            .unwrap();
        tag.insert_picture(picture(PictureType::CoverBack, 3), Some(info))
            .unwrap();
        let mut comments = Vec::new();
        tag.dump_to(&mut comments, WriteOptions::new().preferred_padding(0))
            .unwrap();

        let mut flac = b"fLaC".to_vec();
        let mut block = |kind, data: &[u8]| {
            flac.push(kind);
            flac.extend_from_slice(&(data.len() as u32).to_be_bytes()[1..]);
            flac.extend_from_slice(data);
        };
        block(0, &[0; 34]);
        block(2, APPLICATION);
        block(4, &comments);
        block(
            6,
            &picture(PictureType::CoverFront, 2).as_flac_bytes(info, false),
        );
        block(
            6,
            &picture(PictureType::Leaflet, 4).as_flac_bytes(info, false),
        );
        block(0x81, &[0; 32]);
        flac.extend_from_slice(audio);
        flac
    }

    #[test]
    fn set_tag_field_replaces_and_removes_values() {
        let mut tag = VorbisComments::new();
        tag.insert("TITLE".to_string(), "old title".to_string());

        Embedder::set_tag_field(&mut tag, "TITLE", " new title ");
        assert_eq!(tag.get("TITLE"), Some("new title"));

        Embedder::set_tag_field(&mut tag, "TITLE", "  ");
        assert_eq!(tag.get("TITLE"), None);
    }

    #[test]
    fn writes_artists_as_multiple_fields() {
        let mut tag = VorbisComments::new();
        let artists = vec![
            " artist one ".to_string(),
            "".to_string(),
            "artist two".to_string(),
        ];

        Embedder::set_artists(&mut tag, &artists);

        assert_eq!(
            tag.get_all("ARTIST").collect::<Vec<_>>(),
            ["artist one", "artist two"]
        );
    }

    #[test]
    fn writes_full_date_and_compatible_year() {
        let mut tag = VorbisComments::new();

        Embedder::set_date_fields(&mut tag, "2026-08-28");

        assert_eq!(tag.get("DATE"), Some("2026-08-28"));
        assert_eq!(tag.get("YEAR"), Some("2026"));
    }

    #[test]
    fn removes_stale_year_when_date_has_no_valid_year() {
        let mut tag = VorbisComments::new();
        tag.insert("YEAR".to_string(), "1999".to_string());

        Embedder::set_date_fields(&mut tag, "unknown");

        assert_eq!(tag.get("DATE"), Some("unknown"));
        assert_eq!(tag.get("YEAR"), None);
    }

    #[test]
    fn reads_each_artist_field_without_guessing_delimiters() {
        let mut tag = VorbisComments::new();
        tag.push("ARTIST".to_string(), "artist one; artist two".to_string());
        tag.push("ARTIST".to_string(), "artist three".to_string());

        assert_eq!(
            artists_from_tag(&tag),
            ["artist one; artist two", "artist three"]
        );
    }

    #[test]
    fn resizes_only_netease_cover_urls() {
        let original =
            Url::parse("https://p2.music.126.net/Ezo6K3rPFowvnkDtxf-w6Q==/109951172321459335.jpg")
                .unwrap();
        let expected = format!("{original}?param=500y500");
        let thumbnail = netease_cover_thumbnail(&original).unwrap();
        assert_eq!(thumbnail.as_str(), expected);
        assert!(netease_cover_thumbnail(&thumbnail).is_none());

        let mut original = original;
        original.set_query(Some("image=1&param=1200y1200"));
        assert_eq!(
            netease_cover_thumbnail(&original).unwrap().query(),
            Some("image=1&param=500y500")
        );

        for host in [
            "img3.kuwo.cn",
            "music.126.net.example.com",
            "notmusic.126.net",
        ] {
            let url = Url::parse(&format!("https://{host}/cover.jpg")).unwrap();
            assert!(netease_cover_thumbnail(&url).is_none());
        }
    }

    #[test]
    fn detects_cover_format_from_signature_and_rejects_everything_else() {
        let (picture, _) = front_cover(PNG.to_vec()).expect("PNG 签名应被接受");
        assert_eq!(picture.mime_type(), Some(&MimeType::Png));
        assert_eq!(picture.pic_type(), PictureType::CoverFront);

        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46];
        let (picture, _) = front_cover(jpeg.to_vec()).expect("JPEG 签名应被接受");
        assert_eq!(picture.mime_type(), Some(&MimeType::Jpeg));

        // 只接受 FLAC 常用的 PNG/JPEG；GIF 之类的格式即便能被识别也要拒绝。
        let gif = [b'G', b'I', b'F', b'8', b'9', b'a', 0x01, 0x02];
        assert!(matches!(
            front_cover(gif.to_vec()),
            Err(TagError::UnsupportedCoverFormat)
        ));

        // 不足 8 字节时无法判定签名
        assert!(front_cover(vec![0xFF, 0xD8, 0xFF]).is_err());
    }
}
