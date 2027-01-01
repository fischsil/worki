use tokio::process::Command;
use worki_isolation::ssh::shell_quote;
use worki_isolation::{Isolation, LaunchRequest};

use super::commands_from::config;
use super::*;
use crate::service::blocking;

/// Git in the isolation of a worktree's agent, so that hooks and nested repositories, which the
/// agent can write, don't run commands as the user.
pub struct IsolatedGit {
    pub isolation: Isolation,
    pub env: Vec<(String, String)>,
}

impl IsolatedGit {
    pub(super) async fn git(&self, worktree: &Path, args: &[&str]) -> Result<String> {
        let mine = r"^(user\.(name|email)|core\.autocrlf)$";
        let mine = config(&Host::Local, worktree, &["-z", "--get-regexp", mine]).await?;
        let carried = mine
            .split_terminator('\0')
            .map(|s| s.replacen('\n', "=", 1));
        // The user id in a container isn't the one that owns the files, and has no signing key.
        let fixed = ["safe.directory=*", "commit.gpgsign=false"].map(String::from);
        let settings = carried.chain(fixed).flat_map(|s| ["-c".to_owned(), s]);
        let words: Vec<String> = ["git".to_owned()]
            .into_iter()
            .chain(settings)
            .chain(args.iter().map(|a| a.to_string()))
            .map(|word| shell_quote(&word))
            .collect();
        let req = LaunchRequest {
            cwd: worktree.into(),
            command: Some(words.join(" ")),
            interactive: false,
            stdin: false,
            env: self.env.clone(),
            session: None,
        };
        let isolation = self.isolation.clone();
        let launch = blocking(move || isolation.backend().launch(&req)).await?;
        let out = crate::host::run(Command::from(launch.command())).await?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(Error::git(args.join(" "), &out))
        }
    }

    /// Fails when `files` go through a filter (Git LFS) that only the user has: git would leave it
    /// out without a word and commit the wrong contents.
    pub(super) async fn check_filters(&self, worktree: &Path, files: &[String]) -> Result<()> {
        let mut args = vec!["check-attr", "-z", "filter", "--"];
        args.extend(files.iter().map(String::as_str));
        let attributes = Host::Local.git(worktree, args).await?;
        let mut filters: Vec<&str> = attributes.split('\0').skip(2).step_by(3).collect();
        filters.sort_unstable();
        filters.dedup();
        for filter in filters {
            let pattern = format!(r"^filter\.{}\.(clean|process)$", regex_escape(filter));
            let args = ["config", "--get-regexp", &pattern];
            if Host::Local.git(worktree, args).await.is_ok()
                && self.git(worktree, &args).await.is_err()
            {
                return Err(Error::MissingGitFilter(filter.into()));
            }
        }
        Ok(())
    }
}

fn regex_escape(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            (!c.is_alphanumeric())
                .then_some('\\')
                .into_iter()
                .chain([c])
        })
        .collect()
}
