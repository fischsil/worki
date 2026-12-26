//! Attached files that are too large or not text, so they can't go into the message: they are
//! saved where the agent runs, and the message names the path (ADR 0011).

use std::path::Path;

use anyhow::Context;
use worki_isolation::ssh::shell_quote;

use crate::service::blocking;
use crate::{ProjectService, Result};

/// Relative to the home folder of the agent's environment.
const FOLDER: &str = ".worki/attachments";

/// The folder in the agent's environment with a chat's saved attachments, for a shell.
pub(crate) fn folder(session_id: &str) -> String {
    format!("\"$HOME/{FOLDER}/\"{}", shell_quote(session_id))
}

impl ProjectService {
    pub async fn save_attachment(
        &self,
        worktree: &Path,
        session_id: &str,
        name: &str,
        contents: Vec<u8>,
    ) -> Result<String> {
        let project = self.project_at(worktree)?;
        let isolation = self.isolation_for_worktree(&project, worktree)?;
        let instance = self.agent_instance(&project, worktree, &isolation).await?;
        let file = format!(
            "{FOLDER}/{session_id}/{}/{}",
            uuid::Uuid::new_v4().simple(),
            file_name(name)
        );
        blocking(move || {
            instance.write_home_file(Path::new(&file), &contents)?;
            let home = instance.home().context("no home folder")?;
            Ok(format!("{}/{file}", home.display()))
        })
        .await
    }
}

/// What the message says in place of the file's text.
pub fn note(path: &str) -> String {
    format!("This file isn't included here. It is saved at {path}; read what you need from it.")
}

fn file_name(name: &str) -> String {
    let name: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    match name.as_str() {
        "" | "." | ".." => "file".into(),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_never_leaves_its_folder() {
        assert_eq!(file_name("../../.ssh/config"), "config");
        assert_eq!(file_name("a\\b\n.txt"), "b.txt");
        assert_eq!(file_name(".."), "file");
        assert_eq!(file_name("x/"), "file");
    }
}
