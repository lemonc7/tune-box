use topcoat::{Result, context::Cx, runtime::procedure};

use crate::web::{error::ApiError, service};

#[procedure]
pub(crate) async fn sync_library(cx: &Cx) -> Result<std::result::Result<i64, String>> {
    match service(cx).sync_library().await {
        Ok(count) => {
            tracing::info!(song_count = count, "曲库扫描完成");
            Ok(Ok(count))
        }
        Err(error) => Ok(Err(ApiError::from(error).message().to_owned())),
    }
}

#[procedure]
pub(crate) async fn delete_song(cx: &Cx, id: i64) -> Result<String> {
    match service(cx).delete_song(id).await {
        Ok(true) => {
            tracing::info!(song_id = id, "曲库歌曲已删除");
            Ok("歌曲已删除".to_owned())
        }
        Ok(false) => Ok("歌曲不存在".to_owned()),
        Err(error) => Ok(ApiError::from(error).message().to_owned()),
    }
}
