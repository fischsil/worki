use tokio::signal::unix::{signal, SignalKind};

pub async fn requested() {
    let mut term = signal(SignalKind::terminate()).expect("watching SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}
