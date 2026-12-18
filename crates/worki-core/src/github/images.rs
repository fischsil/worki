use super::*;

/// Largest attachment worki downloads.
pub(super) const MAX_IMAGE_BYTES: &str = "20000000";

/// A GitHub attachment (`https://github.com/user-attachments/assets/<id>`, or a repository's
/// `…/assets/<id>`) as a `data:` URL. GitHub serves these only to signed-in users, so they're
/// rendered through its Markdown API, which hands out a short-lived signed link, and downloaded
/// right away. Downloads are kept in the cache folder.
pub async fn attachment_image(host: &Host, worktree: &Path, url: &str) -> Result<String> {
    let id = attachment_id(url)
        .ok_or_else(|| Error::GitHub(format!("not a GitHub attachment: {url}")))?;
    let cached = dirs::cache_dir().map(|d| d.join("worki").join("github-images").join(id));
    if let Some(bytes) = cached.as_ref().and_then(|p| std::fs::read(p).ok()) {
        if let Some(uri) = image_data_uri(&bytes) {
            return Ok(uri);
        }
    }
    let repo = gh(
        host,
        worktree,
        &[
            "repo",
            "view",
            "--json",
            "nameWithOwner",
            "-q",
            ".nameWithOwner",
        ],
    )
    .await?;
    let html = gh(
        host,
        worktree,
        &[
            "api",
            "markdown",
            "-f",
            "mode=gfm",
            "-f",
            &format!("context={}", repo.trim()),
            "-f",
            &format!("text=<img src=\"{url}\">"),
        ],
    )
    .await?;
    let signed = signed_image_src(&html)
        .ok_or_else(|| Error::GitHub("GitHub returned no link for the image".into()))?;
    let out = tokio::process::Command::from(worki_isolation::os::command(
        &worki_isolation::os::tool("curl"),
        ["-sSfL", "--max-filesize", MAX_IMAGE_BYTES, "--", &signed],
    ))
    .output()
    .await?;
    if !out.status.success() {
        return Err(Error::GitHub(format!(
            "couldn't download the image: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let uri = image_data_uri(&out.stdout)
        .ok_or_else(|| Error::GitHub("GitHub didn't return an image".into()))?;
    if let Some(path) = cached {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(path, &out.stdout).ok();
    }
    Ok(uri)
}

pub(super) fn attachment_id(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://github.com/")?;
    let (path, id) = rest.split_once("/assets/")?;
    let id = id.split(['?', '#']).next()?;
    let valid_path = path == "user-attachments" || path.split('/').count() == 2;
    let valid_id = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (valid_path && valid_id).then_some(id)
}

/// The `src` of the first image in rendered Markdown, if it's an https link.
pub(super) fn signed_image_src(html: &str) -> Option<String> {
    let img = &html[html.find("<img")?..];
    let src = &img[img.find(" src=\"")? + 6..];
    let src = &src[..src.find('"')?];
    src.starts_with("https://")
        .then(|| src.replace("&amp;", "&"))
}

/// The bytes as a `data:` URL when they are a PNG, JPEG, GIF or WebP image.
pub(super) fn image_data_uri(bytes: &[u8]) -> Option<String> {
    use base64::Engine;
    let mime = if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{data}"))
}
