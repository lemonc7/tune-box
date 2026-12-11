use time::OffsetDateTime;

use crate::db::Repository;

impl Repository {
    // 下载失败后重新排队
    pub async fn requeue_download(
        &self,
        id: i64,
        version: i64,
        next_retry_at: OffsetDateTime,
        message: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'pending',
                retry_count = retry_count + 1,
                next_retry_at = ?,
                error_message = ?,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status IN ('resolving', 'downloading')
              AND version = ?
            "#,
            next_retry_at,
            message,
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

    // 标签失败后重新排队
    pub async fn requeue_tagging(
        &self,
        id: i64,
        version: i64,
        next_retry_at: OffsetDateTime,
        message: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'downloaded',
                retry_count = retry_count + 1,
                next_retry_at = ?,
                error_message = ?,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'tagging'
              AND version = ?
            "#,
            next_retry_at,
            message,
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

    // pause/cancel/shutdown引起的中断不会消耗重试次数
    pub async fn requeue_interrupted_download(
        &self,
        id: i64,
        version: i64,
        message: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'pending',
                next_retry_at = NULL,
                error_message = ?,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status IN ('resolving', 'downloading')
              AND version = ?
            "#,
            message,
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

    pub async fn requeue_interrupted_tagging(
        &self,
        id: i64,
        version: i64,
        message: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'downloaded',
                next_retry_at = NULL,
                error_message = ?,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'tagging'
              AND version = ?
            "#,
            message,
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

    // 达到指定重试次数，标记失败
    pub async fn mark_failed(
        &self,
        id: i64,
        version: i64,
        message: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'failed',
                next_retry_at = NULL,
                error_message = ?,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status IN ('resolving', 'downloading', 'tagging')
              AND version = ?
            "#,
            message,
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

    pub async fn cancel_download(&self, id: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'cancelling', updated_at = CURRENT_TIMESTAMP
            WHERE id = ? AND status NOT IN ('failed', 'cancelling')
            "#,
            id,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_changed(id);
        }
        Ok(changed)
    }

    pub async fn pause_download(&self, id: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'paused',
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status IN ('pending', 'resolving', 'downloading')
            "#,
            id,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_changed(id);
        }
        Ok(changed)
    }

    pub async fn resume_download(&self, id: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = 'pending',
                next_retry_at = NULL,
                error_message = NULL,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'paused'
            "#,
            id,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_changed(id);
        }
        Ok(changed)
    }

    pub async fn retry_download(&self, id: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = CASE WHEN path IS NULL THEN 'pending' ELSE 'downloaded' END,
                retry_count = 0,
                next_retry_at = NULL,
                error_message = NULL,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND status = 'failed'
            "#,
            id,
        )
        .execute(&self.pool)
        .await?;
        let changed = result.rows_affected() == 1;
        if changed {
            self.notify_download_changed(id);
        }
        Ok(changed)
    }

    pub(super) async fn delete_download_row(
        transaction: &mut sqlx::SqliteConnection,
        id: i64,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            DELETE FROM downloads
            WHERE id = ?
              AND status = 'failed'
            "#,
            id,
        )
        .execute(transaction)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn cancelling_downloads(&self) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar!("SELECT id FROM downloads WHERE status = 'cancelling'")
            .fetch_all(&self.pool)
            .await
    }

    pub(super) async fn remove_cancelling_download(&self, id: i64) -> Result<(), sqlx::Error> {
        let result = sqlx::query!(
            "DELETE FROM downloads WHERE id = ? AND status = 'cancelling'",
            id
        )
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 1 {
            self.notify_download_changed(id);
        }
        Ok(())
    }

    // 恢复数据库中执行到一半的下载任务状态
    pub async fn recover_interrupted(&self) -> Result<u64, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = CASE
                    WHEN status IN ('resolving', 'downloading') THEN 'pending'
                    WHEN status = 'tagging' THEN 'downloaded'
                END,
                version = version + 1,
                next_retry_at = NULL,
                error_message = '上一次执行意外中断，任务已恢复',
                updated_at = CURRENT_TIMESTAMP
            WHERE status IN ('resolving', 'downloading', 'tagging')
            "#,
        )
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    // 恢复一个异常退出的worker,通过版本条件防止旧worker覆盖后来重新领取的任务
    pub async fn recover_worker(
        &self,
        id: i64,
        version: i64,
        message: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(
            r#"
            UPDATE downloads
            SET status = CASE
                    WHEN status IN ('resolving', 'downloading') THEN 'pending'
                    WHEN status = 'tagging' THEN 'downloaded'
                END,
                next_retry_at = NULL,
                error_message = ?,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?
              AND version = ?
              AND status IN ('resolving', 'downloading', 'tagging')
            "#,
            message,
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
}
