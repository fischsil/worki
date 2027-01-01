use worki_isolation::ProtectedPath;

use super::*;

/// What in `worktree` the user's own git runs commands from, by the user's config: the hooks
/// folder and included config files. An agent that could write them would run as the user.
pub async fn runs_commands_from(host: &Host, worktree: &Path) -> Result<Vec<ProtectedPath>> {
    let root = host.canonical(worktree).await;
    let mut found = Vec::new();
    let set = config(
        host,
        worktree,
        &[
            "-z",
            "--type=path",
            "--show-origin",
            "--get-regexp",
            r"^(core\.hookspath|include(if\..*)?\.path)$",
        ],
    )
    .await?;
    let mut hooks = None;
    let mut fields = set.split('\0');
    while let (Some(origin), Some(entry)) = (fields.next(), fields.next()) {
        let Some((key, value)) = entry.split_once('\n') else {
            continue;
        };
        if key == "core.hookspath" {
            hooks = Some(value);
        } else if let Some(origin) = origin.strip_prefix("file:") {
            let origin = root.join(origin);
            let dir = host.canonical(origin.parent().unwrap_or(&root)).await;
            found.extend(inside(&root, &dir.join(value)).map(|path| ProtectedPath {
                path,
                is_dir: false,
            }));
        }
    }
    let hooks = hooks.filter(|h| !h.is_empty());
    found.extend(
        hooks
            .and_then(|hooks| inside(&root, &root.join(hooks)))
            .map(|path| ProtectedPath {
                path: with_husky_scripts(path),
                is_dir: true,
            }),
    );
    found.sort();
    found.dedup();
    Ok(found)
}

pub async fn hooks_in_checkout(host: &Host, worktree: &Path) -> Result<bool> {
    let found = runs_commands_from(host, worktree).await?;
    Ok(found.iter().any(|p| p.is_dir))
}

/// Fails when `worktree` has a `config.worktree` that git ignores for now: git itself writes one
/// only after turning `extensions.worktreeConfig` on, so an agent may have left it there for when
/// that happens.
pub async fn refuse_planted_config(host: &Host, worktree: &Path) -> Result<()> {
    let file = git_dir(host, worktree).await?.join("config.worktree");
    let text = host.read_to_string(&file).await?.unwrap_or_default();
    if text.trim().is_empty() {
        return Ok(());
    }
    let on = ["--type=bool", "--get", "extensions.worktreeConfig"];
    match config(host, worktree, &on).await?.trim() {
        "true" => Ok(()),
        _ => Err(Error::PlantedGitConfig(file)),
    }
}

pub async fn git_dir(host: &Host, worktree: &Path) -> Result<PathBuf> {
    let args = ["rev-parse", "--path-format=absolute", "--git-dir"];
    let dir = host.git(worktree, args).await?;
    Ok(dir.trim_end_matches(['\n', '\r']).into())
}

pub(super) async fn config(host: &Host, worktree: &Path, args: &[&str]) -> Result<String> {
    let (_, out) = host
        .git_output(worktree, ["config"].iter().chain(args), &[])
        .await?;
    match out.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Some(1) => Ok(String::new()),
        _ => Err(Error::git(format!("config {}", args.join(" ")), &out)),
    }
}

/// `path` relative to `root`, when it is below it and not in `.git`, which is protected already.
fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut resolved = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            part => resolved.push(part),
        }
    }
    let path = resolved.strip_prefix(root).ok()?;
    let first = path.components().next()?;
    (!first.as_os_str().eq_ignore_ascii_case(".git")).then(|| path.to_path_buf())
}

/// Husky points git at `.husky/_`, whose files run the scripts next to that folder.
fn with_husky_scripts(hooks: PathBuf) -> PathBuf {
    match hooks.parent() {
        Some(dir) if hooks.ends_with("_") && !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => hooks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn repo() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        Host::Local.git(&repo, ["init", "-q"]).await.unwrap();
        (root, repo)
    }

    async fn set(repo: &Path, key: &str, value: &str) {
        Host::Local.git(repo, ["config", key, value]).await.unwrap();
    }

    async fn found(repo: &Path) -> Vec<(String, bool)> {
        runs_commands_from(&Host::Local, repo)
            .await
            .unwrap()
            .into_iter()
            .map(|p| (p.path.to_string_lossy().replace('\\', "/"), p.is_dir))
            .collect()
    }

    #[tokio::test]
    async fn finds_hooks_and_included_config_in_the_checkout() {
        let (root, repo) = repo().await;
        set(&repo, "core.hooksPath", ".husky/_").await;
        set(&repo, "include.path", "../tools/gitconfig").await;
        set(&repo, "includeIf.gitdir:/x/.path", "../missing").await;
        std::fs::create_dir(repo.join("tools")).unwrap();
        std::fs::write(repo.join("tools/gitconfig"), "[include]\npath = nested\n").unwrap();
        let expected = [
            (".husky", true),
            ("missing", false),
            ("tools/gitconfig", false),
            ("tools/nested", false),
        ]
        .map(|(p, dir)| (p.to_owned(), dir));
        assert_eq!(found(&repo).await, expected);

        set(&repo, "core.hooksPath", "tools/./x/../hooks").await;
        assert!(found(&repo).await.contains(&("tools/hooks".into(), true)));
        drop(root);
    }

    #[tokio::test]
    async fn leaves_out_what_agents_cannot_write_anyway() {
        let (root, repo) = repo().await;
        set(&repo, "core.hooksPath", ".git/hooks").await;
        let outside = root.path().join("mine");
        set(&repo, "include.path", &outside.to_string_lossy()).await;
        assert_eq!(found(&repo).await, []);
    }

    #[tokio::test]
    async fn refuses_a_worktree_config_git_does_not_use_yet() {
        let (_root, repo) = repo().await;
        let check = || refuse_planted_config(&Host::Local, &repo);
        check().await.unwrap();
        let file = repo.join(".git/config.worktree");
        std::fs::write(&file, "").unwrap();
        check().await.unwrap();
        std::fs::write(&file, "[core]\nfsmonitor = x\n").unwrap();
        assert!(matches!(
            check().await,
            Err(Error::PlantedGitConfig(path)) if path.ends_with(".git/config.worktree")
        ));
        set(&repo, "extensions.worktreeConfig", "true").await;
        check().await.unwrap();
    }
}
