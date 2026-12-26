//! Image files an agent shows in its answers, read where the agent runs.

use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use worki_isolation::{ssh::shell_quote, Isolation, LaunchRequest};

use crate::github::image_data_uri;
use crate::service::blocking;
use crate::setup::run_captured;
use crate::{Error, ProjectService, Result};

const MAX_BYTES: u64 = 5 * 1024 * 1024;

impl ProjectService {
    /// The image file as a `data:` URL, read in the worktree's isolation.
    pub async fn image_file(&self, worktree: &Path, path: &Path) -> Result<String> {
        let project = self.project_at(worktree)?;
        let isolation = self.isolation_for_worktree(&project, worktree)?;
        read(isolation, worktree, path).await
    }
}

async fn read(isolation: Isolation, worktree: &Path, path: &Path) -> Result<String> {
    let command = format!(
        "f={}; [ -f \"$f\" ] || {{ echo 'there is no such file' >&2; exit 1; }}; \
[ $(wc -c < \"$f\") -le {MAX_BYTES} ] || {{ echo 'the image is larger than 5 MB' >&2; exit 1; }}; \
base64 < \"$f\"",
        shell_quote(&path.to_string_lossy())
    );
    let req = LaunchRequest {
        cwd: worktree.into(),
        command: Some(command),
        interactive: false,
        stdin: false,
        env: Vec::new(),
        session: None,
    };
    let launch = blocking(move || isolation.backend().launch(&req)).await?;
    let base64: String = run_captured(launch).await?.split_whitespace().collect();
    STANDARD
        .decode(base64)
        .ok()
        .and_then(|bytes| image_data_uri(&bytes))
        .ok_or_else(|| Error::Isolation("it isn't a PNG, JPEG, GIF or WebP image".into()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_a_large_image_with_a_quoted_relative_name() {
        let dir = tempfile::tempdir().unwrap();
        let name = "it's $(a) shot.png";
        let bytes = [b"\x89PNG".as_slice(), &vec![7; 4 << 20]].concat();
        std::fs::write(dir.path().join(name), &bytes).unwrap();
        let shown = read(Isolation::None, dir.path(), Path::new(name)).await;
        assert!(shown.unwrap() == image_data_uri(&bytes).unwrap());
    }

    #[tokio::test]
    async fn refuses_other_files_missing_ones_and_large_ones() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        let error = async || {
            let shown = read(Isolation::None, dir.path(), &file).await;
            shown.unwrap_err().to_string()
        };
        assert!(error().await.contains("no such file"));
        std::fs::write(&file, "secret").unwrap();
        assert!(error().await.contains("isn't a PNG"));
        std::fs::write(&file, vec![0; MAX_BYTES as usize + 1]).unwrap();
        assert!(error().await.contains("larger than 5 MB"));
    }
}
