#![recursion_limit = "256"]

mod api_error;
mod app;
mod backend;
mod config;
mod db;
mod download;
mod error;
mod events;
mod library;
mod manager;
mod mcp;
mod music;
mod net;
mod presentation;
mod provider;
mod request;
mod server;
mod service;
mod tag;
mod ui;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    server::run().await
}

fn init_tracing() {
    use tracing::Level;
    use tracing_subscriber::{EnvFilter, fmt, fmt::time::ChronoLocal};

    let level = if cfg!(debug_assertions) {
        Level::DEBUG
    } else {
        Level::INFO
    };
    let filter = EnvFilter::builder()
        .with_default_directive(level.into())
        .from_env_lossy()
        .add_directive("hyper_util=warn".parse().expect("有效的日志过滤规则"));

    fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_timer(ChronoLocal::new("%Y-%m-%d %H:%M:%S".to_owned()))
        .with_ansi(std::env::var_os("NO_COLOR").is_none())
        .init();
}
