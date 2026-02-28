use anyhow::Result;

#[cfg(feature = "preview-window")]
use aether_compositor::preview_app::PreviewApp;

#[cfg(feature = "preview-window")]
fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("aether_compositor=debug,info")
        .init();

    PreviewApp::new()?.run()
}
