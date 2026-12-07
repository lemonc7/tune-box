#![recursion_limit = "256"]

mod app;
mod backend;
mod components;
mod config;
mod db;
mod domain;
mod server;
mod web;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    server::run().await
}

fn init_tracing() {
    use tracing::Level;
    use tracing_subscriber::{EnvFilter, fmt};

    let level = if cfg!(debug_assertions) {
        Level::DEBUG
    } else {
        Level::INFO
    };
    let filter = EnvFilter::builder()
        .with_default_directive(level.into())
        .from_env_lossy()
        .add_directive("hyper_util=warn".parse().expect("有效的日志过滤规则"));
    let timer: fn(&mut fmt::format::Writer<'_>) -> std::fmt::Result = |writer| {
        write!(
            writer,
            "{}",
            jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S")
        )
    };

    fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_timer(timer)
        .with_ansi(std::env::var_os("NO_COLOR").is_none())
        .init();
}
