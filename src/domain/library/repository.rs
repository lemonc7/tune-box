use crate::domain::library::Song;
use sqlx::{QueryBuilder, Row, Sqlite, types::Json};

use crate::{db::Repository, domain::music::Metadata};

const MAX_SEARCH_KEYWORDS: usize = 5;

pub struct ScannedSong {
    pub path: String,
    pub name: String,
    pub size: i64,
    pub artists: Vec<String>,
}

impl Repository {
    // 将任务的来源和元数据原子转入曲库。
    pub async fn complete_with_song(
        &self,
        id: i64,
        version: i64,
        final_path: &str,
        size: i64,
        metadata: &Metadata,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let source = sqlx::query!(
            r#"
            DELETE FROM downloads
            WHERE id = ?
              AND status = 'tagging'
              AND version = ?
            RETURNING provider AS "provider!", track_id AS "track_id!"
            "#,
            id,
            version,
        )
        .fetch_optional(&mut *tx)
        .await?;

        let Some(source) = source else {
            return Ok(false);
        };

        let metadata_json = Json(metadata);
        let song_id = sqlx::query_scalar!(
            r#"
            INSERT INTO songs (path, name, size, provider, track_id, metadata)
            VALUES (?, ?, ?, ?, ?, ?)
            ON CONFLICT(path) DO UPDATE SET
                name = excluded.name,
                size = excluded.size,
                provider = excluded.provider,
                track_id = excluded.track_id,
                metadata = excluded.metadata,
                updated_at = CURRENT_TIMESTAMP
            RETURNING id
            "#,
            final_path,
            metadata.name,
            size,
            source.provider,
            source.track_id,
            metadata_json,
        )
        .fetch_one(&mut *tx)
        .await?;

        // 先删除歌曲对应的歌手，再插入新的，防止旧数据残留
        sqlx::query!("DELETE FROM song_artists WHERE song_id = ?", song_id)
            .execute(&mut *tx)
            .await?;

        // 插入歌手
        for artist in &metadata.artists {
            let artist = artist.trim();
            if artist.is_empty() {
                continue;
            }

            sqlx::query!(
                r#"
                INSERT INTO song_artists (song_id, artist)
                VALUES (?, ?)
                ON CONFLICT(song_id, artist) DO NOTHING
                "#,
                song_id,
                artist,
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        self.notify_download_changed(id);
        Ok(true)
    }

    // 获取歌曲记录，支持动态查询
    pub async fn list_songs(
        &self,
        keywords: &[&str],
        before_id: i64,
        limit: i64,
    ) -> Result<Vec<Song>, sqlx::Error> {
        let mut query = QueryBuilder::<Sqlite>::new(
            r#"
            SELECT
                s.id,
                s.path,
                s.name,
                s.size,
                COALESCE(
                    (
                        SELECT json_group_array(ordered.artist)
                        FROM (
                            SELECT sa.artist
                            FROM song_artists AS sa
                            WHERE sa.song_id = s.id
                            ORDER BY sa.artist
                        ) AS ordered
                    ),
                    '[]'
                ) AS artists,
                s.provider,
                s.track_id,
                s.metadata
            FROM songs AS s
            WHERE s.id <
            "#,
        );
        query.push_bind(before_id);

        let keywords = keywords
            .iter()
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .take(MAX_SEARCH_KEYWORDS)
            // SQLite 内置 lower() 只处理 ASCII；常量在 Rust 侧转换一次，避免每行重复调用。
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>();

        for keyword in &keywords {
            query.push(
                r#"
                AND (
                    instr(lower(s.name),
                "#,
            );
            query.push_bind(keyword);

            query.push(
                r#"
                ) > 0
                OR EXISTS (
                    SELECT 1
                    FROM song_artists AS sa
                    WHERE sa.song_id = s.id
                      AND instr(lower(sa.artist),
                "#,
            );

            query.push_bind(keyword);

            query.push(
                r#"
                    ) > 0
                  )
                )
                "#,
            );
        }

        query.push(" ORDER BY s.id DESC LIMIT ");
        query.push_bind(limit);

        query
            .build()
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(|row| {
                let path: String = row.try_get("path")?;
                let extension = std::path::Path::new(&path)
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                Ok(Song {
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                    artists: row.try_get::<Json<Vec<String>>, _>("artists")?.0,
                    provider: row.try_get("provider")?,
                    track_id: row.try_get("track_id")?,
                    metadata: row
                        .try_get::<Option<Json<Metadata>>, _>("metadata")?
                        .map(|metadata| metadata.0),
                    extension,
                    size: row.try_get("size")?,
                })
            })
            .collect()
    }

    // 获取歌曲总数
    pub async fn count_songs(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar!("SELECT COUNT(*) FROM songs")
            .fetch_one(&self.pool)
            .await
    }

    // 同步本地曲库
    pub async fn sync_library(
        &self,
        songs: &[ScannedSong],
        scan_token: &str,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        for song in songs {
            // 先插入/更新歌曲
            let song_id = sqlx::query_scalar!(
                r#"
                INSERT INTO songs (path, name, size, scan_token)
                VALUES (?, ?, ?, ?)
                ON CONFLICT(path) DO UPDATE SET
                    name = excluded.name,
                    size = excluded.size,
                    scan_token = excluded.scan_token,
                    updated_at = CURRENT_TIMESTAMP
                RETURNING id
                "#,
                song.path,
                song.name,
                song.size,
                scan_token,
            )
            .fetch_one(&mut *tx)
            .await?;

            // 删除歌手再添加
            sqlx::query!("DELETE FROM song_artists WHERE song_id = ?", song_id)
                .execute(&mut *tx)
                .await?;

            for artist in song
                .artists
                .iter()
                .map(|artist| artist.trim())
                .filter(|artist| !artist.is_empty())
            {
                sqlx::query!(
                    r#"
                INSERT INTO song_artists (song_id, artist)
                VALUES (?, ?)
                ON CONFLICT(song_id, artist) DO NOTHING
                "#,
                    song_id,
                    artist,
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // 删除不存在的歌曲记录
        sqlx::query!("DELETE FROM songs WHERE scan_token != ?", scan_token)
            .execute(&mut *tx)
            .await?;

        tx.commit().await
    }

    pub async fn get_song_path(&self, id: i64) -> Result<Option<String>, sqlx::Error> {
        Ok(sqlx::query!("SELECT path FROM songs WHERE id = ?", id)
            .fetch_optional(&self.pool)
            .await?
            .map(|row| row.path))
    }

    pub async fn delete_song(&self, id: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!("DELETE FROM songs WHERE id = ?", id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::music::Metadata;

    use crate::db::{Repository, connect_memory};

    #[tokio::test]
    async fn scan_preserves_source_and_metadata_for_downloaded_songs() {
        let repository = Repository::new(connect_memory().await.unwrap());
        let metadata = Metadata {
            name: "下载歌曲".to_owned(),
            artists: vec!["歌手".to_owned()],
            album: "专辑".to_owned(),
            album_artist: "专辑艺人".to_owned(),
            date: "2026".to_owned(),
            cover_url: "https://example.com/cover.jpg".to_owned(),
            track_number: "1".to_owned(),
            disc_number: "1".to_owned(),
        };
        sqlx::query("INSERT INTO songs (path, name, size, provider, track_id, metadata) VALUES (?, ?, ?, ?, ?, ?)")
            .bind("/music/download.flac")
            .bind("下载歌曲")
            .bind(1024_i64)
            .bind("provider")
            .bind("track")
            .bind(sqlx::types::Json(&metadata))
            .execute(&repository.pool)
            .await
            .unwrap();
        repository
            .sync_library(
                &[
                    super::ScannedSong {
                        path: "/music/download.flac".into(),
                        name: "下载歌曲".into(),
                        size: 1024,
                        artists: vec!["歌手".into()],
                    },
                    super::ScannedSong {
                        path: "/music/local.flac".into(),
                        name: "本地歌曲".into(),
                        size: 2048,
                        artists: vec![],
                    },
                ],
                "scan",
            )
            .await
            .unwrap();

        let songs = repository.list_songs(&[], i64::MAX, 10).await.unwrap();
        let downloaded = songs.iter().find(|song| song.name == "下载歌曲").unwrap();
        let local = songs.iter().find(|song| song.name == "本地歌曲").unwrap();

        assert_eq!(downloaded.metadata.as_ref(), Some(&metadata));
        assert_eq!(downloaded.provider.as_deref(), Some("provider"));
        assert_eq!(downloaded.track_id.as_deref(), Some("track"));
        assert_eq!(local.provider, None);
        assert_eq!(local.track_id, None);
        assert_eq!(local.metadata, None);
    }
}
