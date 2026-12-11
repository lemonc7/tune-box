use crate::{
    db::Repository,
    domain::download::{
        Download, DownloadAction, DownloadCursor, DownloadSnapshot, DownloadTask, Status,
    },
    domain::music::Metadata,
};
use sqlx::types::Json;

#[derive(Debug, Clone)]
pub struct DownloadRecord {
    pub id: i64,
    pub provider: String,
    pub track_id: String,
    pub metadata: Json<Metadata>,
    pub status: Status,
    pub downloaded_bytes: i64,
    pub total_bytes: Option<i64>,
    pub version: i64,
    pub retry_count: i64,
    pub path: Option<String>,
    pub error_message: Option<String>,
}

impl From<DownloadRecord> for Download {
    fn from(value: DownloadRecord) -> Self {
        Self {
            id: value.id,
            provider: value.provider,
            track_id: value.track_id,
            metadata: value.metadata.0,
            status: value.status,
            downloaded_bytes: value.downloaded_bytes,
            total_bytes: value.total_bytes,
            error_message: value.error_message,
        }
    }
}

impl Repository {
    pub async fn get_download(&self, id: i64) -> Result<Option<DownloadRecord>, sqlx::Error> {
        sqlx::query_as!(
            DownloadRecord,
            r#"
            SELECT
                id,
                provider,
                track_id,
                metadata AS "metadata!: Json<Metadata>",
                status AS "status!: Status",
                downloaded_bytes,
                total_bytes,
                version,
                retry_count,
                path,
                error_message
            FROM downloads
            WHERE id = ?
            "#,
            id,
        )
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn add_download(
        &self,
        provider: &str,
        track_id: &str,
        metadata: &Metadata,
    ) -> Result<Option<i64>, sqlx::Error> {
        let metadata = Json(metadata);

        let id = sqlx::query_scalar!(
            r#"
            INSERT INTO downloads (
                provider,
                track_id,
                metadata
            )
            SELECT ?, ?, ?
            WHERE NOT EXISTS (
                SELECT 1 FROM songs WHERE provider = ? AND track_id = ?
            )
            ON CONFLICT(provider, track_id) DO NOTHING
            RETURNING id
            "#,
            provider,
            track_id,
            metadata,
            provider,
            track_id,
        )
        .fetch_optional(&self.pool)
        .await?;
        if let Some(id) = id {
            self.notify_download_changed(id);
        }
        Ok(id)
    }

    pub async fn list_downloads(
        &self,
        before_id: i64,
        limit: i64,
    ) -> Result<Vec<DownloadRecord>, sqlx::Error> {
        sqlx::query_as!(
            DownloadRecord,
            r#"
            SELECT
                id,
                provider,
                track_id,
                metadata AS "metadata!: Json<Metadata>",
                status AS "status!: Status",
                downloaded_bytes,
                total_bytes,
                version,
                retry_count,
                path,
                error_message
            FROM downloads
            WHERE id < ? AND status != 'cancelling'
            ORDER BY id DESC
            LIMIT ?
            "#,
            before_id,
            limit,
        )
        .fetch_all(&self.pool)
        .await
    }

    pub(crate) async fn download_snapshot(
        &self,
        before: Option<DownloadCursor>,
        limit: i64,
    ) -> Result<DownloadSnapshot, sqlx::Error> {
        let mut query = sqlx::QueryBuilder::new(format!(
            "SELECT id, version, provider, metadata, status, downloaded_bytes, total_bytes,
                    CAST(strftime('%s', next_retry_at) AS INTEGER) AS next_retry_at,
                    retry_count, path IS NOT NULL AS reuse_audio, error_message,
                    {CATEGORY_SQL} AS status_group
             FROM downloads WHERE {CATEGORY_SQL} < 2"
        ));
        if let Some(before) = before {
            query
                .push(" AND status_group >= ")
                .push_bind(before.group)
                .push(" AND (status_group > ")
                .push_bind(before.group)
                .push(" OR id < ")
                .push_bind(before.id)
                .push(")");
        }
        query
            .push(" ORDER BY status_group, id DESC LIMIT ")
            .push_bind(limit + 1);
        let mut rows: Vec<DownloadTaskRow> = query.build_query_as().fetch_all(&self.pool).await?;
        let has_more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = if has_more {
            rows.last().map(|row| DownloadCursor {
                group: row.status_group,
                id: row.id,
            })
        } else {
            None
        };
        Ok(DownloadSnapshot {
            tasks: rows.into_iter().map(Into::into).collect(),
            next_cursor,
        })
    }

    pub async fn count_attention_downloads(&self) -> Result<i64, sqlx::Error> {
        count_attention_downloads(&mut *self.pool.acquire().await?).await
    }

    // 原子领取下一个任务，优先领取准备打标签的任务
    pub async fn claim_next(
        &self,
        running_ids: &[i64],
    ) -> Result<Option<DownloadRecord>, sqlx::Error> {
        // 暂停/取消后的旧worker可能尚未完全退出，把当前仍在运行的任务排除掉
        let running_ids = Json(running_ids);
        let download = sqlx::query_as!(
            DownloadRecord,
            r#"
            UPDATE downloads
                SET status = CASE status
                    WHEN 'pending' THEN 'resolving'
                    WHEN 'downloaded' THEN 'tagging'
                END,
                version = version + 1,
                next_retry_at = NULL,
                error_message = NULL,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = (
                SELECT id FROM downloads
                WHERE status IN ('pending', 'downloaded')
                  AND id NOT IN (
                      SELECT CAST(value AS INTEGER)
                      FROM json_each(?)
                  )
                  AND (
                      next_retry_at IS NULL
                      OR julianday(next_retry_at) <= julianday('now')
                  )
                ORDER BY
                    CASE status
                        WHEN 'downloaded' THEN 0
                        ELSE 1
                    END,
                    COALESCE(next_retry_at, created_at),
                    created_at,
                    id
                LIMIT 1
            )
            RETURNING
                id,
                provider,
                track_id,
                metadata AS "metadata!: Json<Metadata>",
                status AS "status!: Status",
                downloaded_bytes,
                total_bytes,
                version,
                retry_count,
                path,
                error_message
            "#,
            running_ids,
        )
        .fetch_optional(&self.pool)
        .await?;
        if let Some(download) = &download {
            self.notify_download_changed(download.id);
        }
        Ok(download)
    }

    pub async fn mark_downloading(&self, id: i64, version: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'downloading',
                error_message = NULL,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'resolving'
              AND version = ?
            "#,
            id,
            version,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_changed(id);
        }
        Ok(changed)
    }

    pub async fn mark_downloaded(
        &self,
        id: i64,
        version: i64,
        path: &str,
        size: i64,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'downloaded',
                path = ?,
                downloaded_bytes = ?,
                total_bytes = ?,
                retry_count = 0,
                next_retry_at = NULL,
                error_message = NULL,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'downloading'
              AND version = ?
            "#,
            path,
            size,
            size,
            id,
            version,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_changed(id);
        }
        Ok(changed)
    }

    pub async fn update_progress(
        &self,
        id: i64,
        version: i64,
        downloaded: i64,
        total: Option<i64>,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET downloaded_bytes = ?,
                total_bytes = COALESCE(?, total_bytes),
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'downloading'
              AND version = ?
            "#,
            downloaded,
            total,
            id,
            version,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_progress(id, version, downloaded, total);
        }
        Ok(changed)
    }
}

#[derive(sqlx::FromRow)]
struct DownloadTaskRow {
    id: i64,
    version: i64,
    provider: String,
    metadata: Json<Metadata>,
    status: Status,
    downloaded_bytes: i64,
    total_bytes: Option<i64>,
    next_retry_at: Option<i64>,
    retry_count: i64,
    reuse_audio: bool,
    error_message: Option<String>,
    status_group: i64,
}

impl From<DownloadTaskRow> for DownloadTask {
    fn from(row: DownloadTaskRow) -> Self {
        Self {
            id: row.id,
            version: row.version,
            provider: row.provider,
            metadata: row.metadata.0,
            status: row.status,
            downloaded_bytes: row.downloaded_bytes,
            total_bytes: row.total_bytes,
            next_retry_at: row.next_retry_at,
            retry_count: row.retry_count,
            reuse_audio: row.reuse_audio,
            error_message: row.error_message,
            actions: DownloadAction::ALL
                .into_iter()
                .filter(|action| action.allows(row.status))
                .collect(),
        }
    }
}

// Keep this expression aligned with idx_downloads_category_id.
const CATEGORY_SQL: &str = "CASE status
    WHEN 'pending' THEN 0
    WHEN 'resolving' THEN 0
    WHEN 'downloading' THEN 0
    WHEN 'downloaded' THEN 0
    WHEN 'tagging' THEN 0
    WHEN 'failed' THEN 1
    WHEN 'paused' THEN 1
    ELSE 2 END";

async fn count_attention_downloads(
    connection: &mut sqlx::SqliteConnection,
) -> Result<i64, sqlx::Error> {
    sqlx::QueryBuilder::new(format!(
        "SELECT COUNT(*) FROM downloads WHERE {CATEGORY_SQL} = 1"
    ))
    .build_query_scalar()
    .fetch_one(connection)
    .await
}
