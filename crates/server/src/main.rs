//! whiteboard-server: the ai-space service contract (docs/app-spec.md) in Rust.
//!
//! - listens on 127.0.0.1:$PORT only;
//! - answers GET /healthz;
//! - opens the database ai-space provisioned (`DATABASE_URL=sqlite:///abs/path.db`), or
//!   `data/main.db` when run standalone;
//! - logs to stdout/stderr;
//! - exits within a few seconds of SIGTERM, finishing requests in flight.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod app;
mod image;
mod store;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use app::{AppState, router};
use store::Store;

const DEFAULT_PORT: u16 = 9160;

fn database_path() -> Result<PathBuf, String> {
    match std::env::var("DATABASE_URL") {
        Ok(url) if !url.is_empty() => url
            .strip_prefix("sqlite://")
            .map(PathBuf::from)
            .ok_or_else(|| format!("DATABASE_URL must be sqlite:///path, got {url}")),
        _ => Ok(PathBuf::from("data/main.db")),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    let dist = std::env::var("WHITEBOARD_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("dist"));
    let db = match database_path() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let store = match Store::open(&db) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot open {}: {e:?}", db.display());
            return ExitCode::FAILURE;
        }
    };
    if !dist.join("index.html").exists() {
        eprintln!(
            "warning: {} has no index.html; run scripts/build.sh",
            dist.display()
        );
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {addr}: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "whiteboard listening on http://{addr} (db {}, page {})",
        db.display(),
        dist.display()
    );
    let app = router(AppState::new(store), dist);
    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await
    {
        eprintln!("server error: {e}");
        return ExitCode::FAILURE;
    }
    println!("whiteboard stopped");
    ExitCode::SUCCESS
}

/// Resolves on SIGTERM (the supervisor's stop) or Ctrl-C.
async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
    println!("shutting down");
}
