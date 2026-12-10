pub(super) mod downloads;
pub(super) mod mcp;
pub(crate) mod preview;

use crate::{
    domain::{error::ServiceError, music::SearchRequest},
    web::{ApiError, state},
};
use topcoat::{
    Result,
    context::Cx,
    router::{
        content::Json,
        parse_query_params,
        response::{IntoResponse, Response},
        route,
    },
};

#[route(GET "./providers")]
async fn providers(cx: &Cx) -> Result<Response> {
    Json(state(cx).service.providers()).into_response(cx)
}

#[route(GET "./search")]
async fn search(cx: &Cx) -> Result<Response> {
    let request: SearchRequest = match parse_query_params(cx) {
        Ok(request) => request,
        Err(error) => {
            return ApiError::from(ServiceError::InvalidRequest(error.to_string()))
                .into_response(cx);
        }
    };
    match state(cx).service.search(request).await {
        Ok(result) => Json(result).into_response(cx),
        Err(error) => ApiError::from(error).into_response(cx),
    }
}
