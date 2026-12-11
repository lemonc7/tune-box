-- 给songs增加三个字段
ALTER TABLE songs ADD COLUMN provider TEXT;
ALTER TABLE songs ADD COLUMN track_id TEXT
    CHECK ((provider IS NULL AND track_id IS NULL)
        OR (provider IS NOT NULL AND track_id IS NOT NULL));
ALTER TABLE songs ADD COLUMN metadata TEXT CHECK (metadata IS NULL OR json_valid(metadata));

-- 将downloads表中的数据搬到songs中
UPDATE songs
SET (provider, track_id, metadata) = (d.provider, d.track_id, d.metadata)
FROM downloads AS d
WHERE songs.download_id = d.id AND d.status = 'completed';

-- 移除旧索引，给songs加上去重索引
DROP INDEX idx_songs_download_id;
ALTER TABLE songs DROP COLUMN download_id;
CREATE UNIQUE INDEX idx_songs_source ON songs(provider, track_id);

-- 建一张新表用来迁移
CREATE TABLE downloads_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL,
    track_id TEXT NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN (
        'pending', 'resolving', 'downloading', 'downloaded',
        'tagging', 'paused', 'failed', 'cancelling'
    )),
    downloaded_bytes INTEGER NOT NULL DEFAULT 0 CHECK (downloaded_bytes >= 0),
    total_bytes INTEGER CHECK (total_bytes IS NULL OR total_bytes >= 0),
    version INTEGER NOT NULL DEFAULT 0 CHECK (version >= 0),
    retry_count INTEGER NOT NULL DEFAULT 0 CHECK (retry_count >= 0),
    next_retry_at DATETIME,
    path TEXT,
    error_message TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (provider, track_id)
);

-- 移除取消和完成的任务
INSERT INTO downloads_new (
    id, provider, track_id, metadata, status, downloaded_bytes, total_bytes,
    version, retry_count, next_retry_at, path, error_message, created_at, updated_at
)
SELECT id, provider, track_id, metadata, status, downloaded_bytes, total_bytes,
       version, retry_count, next_retry_at, path, error_message, created_at, updated_at
FROM downloads
WHERE status NOT IN ('completed', 'cancelled');

-- 让新任务的ID从旧downloads的最大值继续增长
DELETE FROM sqlite_sequence WHERE name = 'downloads_new';
INSERT INTO sqlite_sequence (name, seq)
SELECT 'downloads_new', COALESCE(MAX(id), 0) FROM downloads;

-- 替换旧表
DROP TABLE downloads;
ALTER TABLE downloads_new RENAME TO downloads;

-- 创建索引
CREATE INDEX idx_downloads_status_retry_created
    ON downloads(status, next_retry_at, created_at, id);
CREATE INDEX idx_downloads_category_id ON downloads(
    CASE status
        WHEN 'pending' THEN 0
        WHEN 'resolving' THEN 0
        WHEN 'downloading' THEN 0
        WHEN 'downloaded' THEN 0
        WHEN 'tagging' THEN 0
        WHEN 'failed' THEN 1
        WHEN 'paused' THEN 1
        ELSE 2
    END,
    id DESC
);
