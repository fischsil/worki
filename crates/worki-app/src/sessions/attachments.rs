use base64::Engine;
use worki_core::attachment_files;

use super::*;

const MAX_FILE: u64 = 100 * 1024 * 1024;

/// Something the user attaches: a file on this computer that worki reads, what the page read
/// itself, or a file it saved before with [`save_attachment`].
#[derive(serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AttachmentInput {
    File {
        path: PathBuf,
    },
    Image {
        name: String,
        media_type: String,
        data: String,
    },
    Text {
        name: String,
        text: String,
    },
    Saved {
        name: String,
        path: String,
    },
}

#[worki_macros::command]
pub async fn send_chat_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
    attachments: Vec<AttachmentInput>,
) -> CmdResult<()> {
    let mut ready = Vec::new();
    for attachment in attachments {
        ready.push(match attachment {
            AttachmentInput::File { path } => attach_file(state, &id, path).await?,
            AttachmentInput::Image {
                name,
                media_type,
                data,
            } => Attachment::image(name, media_type, data).map_err(err)?,
            AttachmentInput::Text { name, text } => Attachment::text(name, text).map_err(err)?,
            AttachmentInput::Saved { name, path } => saved(name, &path),
        });
    }
    state.sessions.send_message(&id, &text, &ready).map_err(err)
}

/// Saves a file from the browser (base64) where the chat's agent runs, and returns its path there.
#[worki_macros::command]
pub async fn save_attachment(
    state: State<'_, AppState>,
    id: String,
    name: String,
    data: String,
) -> CmdResult<String> {
    let contents = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(err)?;
    save(state, &id, &name, contents).await
}

async fn save(state: &AppState, id: &str, name: &str, contents: Vec<u8>) -> CmdResult<String> {
    let worktree = session_info(state, id)?.worktree_path;
    state
        .projects
        .save_attachment(&worktree, id, name, contents)
        .await
        .map_err(err)
}

fn saved(name: String, path: &str) -> Attachment {
    Attachment::Text {
        name,
        text: attachment_files::note(path),
    }
}

async fn attach_file(state: &AppState, id: &str, path: PathBuf) -> CmdResult<Attachment> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let label = name.clone();
    let read = blocking(move || {
        if let Some(inline) = Attachment::from_path(&path)? {
            return Ok(Ok(inline));
        }
        if std::fs::metadata(&path)?.len() > MAX_FILE {
            anyhow::bail!("{label} is too large to attach (files can be up to 100 MB)");
        }
        Ok(Err(std::fs::read(path)?))
    })
    .await?;
    let contents = match read {
        Ok(inline) => return Ok(inline),
        Err(contents) => contents,
    };
    let path = save(state, id, &name, contents).await?;
    Ok(saved(name, &path))
}
