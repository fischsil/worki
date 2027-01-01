use crate::*;

/// What [`Backend::grant_access`] does with an environment made with other settings than it's
/// asked for now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Outdated {
    /// Use it as it is, for work that doesn't depend on them.
    #[default]
    Keep,
    /// Replace it with one made with the new settings; only when nothing runs in it, since
    /// replacing it stops what does.
    Replace,
    /// Refuse to use it: something runs in it, so it can't be replaced, and a session started
    /// in it would run with the old settings.
    Refuse,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// A binary installed on the host can be used inside (same OS).
    pub share_host_install: bool,
    /// An agent's install command can run inside.
    pub install: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Fix {
    /// One-time privileged setup (e.g. create the user, install an image).
    Provision,
    /// Unprivileged per-environment setup (config files inside the environment).
    Prepare,
    /// Give the environment access to a project's files.
    GrantAccess,
    /// Build the environment's image; long-running, with streamed output (`Backend::build_image`).
    BuildImage,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: Option<String>,
    pub fix: Option<Fix>,
}

impl Check {
    /// `passed` and `failed` are full sentences for each outcome, so a red check never reads
    /// like a success.
    pub(crate) fn new(
        id: &str,
        ok: bool,
        passed: impl Into<String>,
        failed: impl Into<String>,
    ) -> Self {
        let label = if ok { passed.into() } else { failed.into() };
        Self {
            id: id.into(),
            label,
            ok,
            detail: None,
            fix: None,
        }
    }

    pub(crate) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(crate) fn fix_if_failed(mut self, fix: Fix) -> Self {
        if !self.ok {
            self.fix = Some(fix);
        }
        self
    }
}

pub trait Backend: Send + Sync {
    fn isolation(&self) -> Isolation;

    /// Turns a request into the process that runs it inside this isolation boundary.
    fn launch(&self, req: &LaunchRequest) -> anyhow::Result<Launch>;

    /// Makes sure the environment can work in `ws`. Cheap when already done; may block.
    fn grant_access(&self, ws: &Workspace) -> anyhow::Result<()>;

    /// Saves the worktree's environment, with everything installed in it, as an image or template
    /// named `tag`, and returns the isolation that creates new environments from it.
    fn save_template(&self, _worktree: &Path, _tag: &str) -> anyhow::Result<Isolation> {
        anyhow::bail!("only container isolations can be saved as a snapshot")
    }

    /// Images or sbx templates on this machine that new environments could start from.
    fn templates(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Like [`Backend::templates`], with when each was created and its size, where the engine
    /// says.
    fn template_details(&self) -> anyhow::Result<Vec<Template>> {
        Ok(self
            .templates()?
            .into_iter()
            .map(|name| Template {
                name,
                id: None,
                created: None,
                size: None,
            })
            .collect())
    }

    /// Removes an image or sbx template named `tag`. The engine refuses while an environment
    /// still runs from it.
    fn delete_template(&self, _tag: &str) -> anyhow::Result<()> {
        anyhow::bail!("only container isolations have snapshots")
    }

    /// What the Agents panel may offer for this isolation.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            share_host_install: false,
            install: true,
        }
    }

    /// The concrete environments file and install operations apply to. One for a user account;
    /// one per existing sandbox for per-worktree backends.
    fn instances(&self) -> anyhow::Result<Vec<Box<dyn Backend>>> {
        Ok(vec![self.isolation().backend()])
    }

    /// The environment serving `ws`'s worktree, when the backend keeps one per worktree.
    fn instance_for(&self, _ws: &Workspace) -> Option<Box<dyn Backend>> {
        None
    }

    /// Whether an agent may have worked in `ws`'s worktree in this isolation.
    fn may_have_run_in(&self, _ws: &Workspace) -> anyhow::Result<bool> {
        Ok(true)
    }

    /// Whether `ws`'s worktree has its environment but it isn't running.
    fn instance_stopped(&self, _ws: &Workspace) -> bool {
        false
    }

    /// The project in `ws` is being removed from worki; drop everything held for it (all its
    /// worktrees' environments, access grants).
    fn forget_project(&self, _ws: &Workspace) -> anyhow::Result<()> {
        Ok(())
    }

    /// The worktree in `ws` is going away; drop anything held for it (e.g. its sandbox).
    fn release(&self, _ws: &Workspace) -> anyhow::Result<()> {
        Ok(())
    }

    /// worki is quitting; pause what can be resumed later.
    fn shutdown(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Whether the environment can run anything right now; the error says what to fix.
    fn ready(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Whether the environment itself still exists (e.g. the user account).
    fn exists(&self) -> bool {
        true
    }

    /// Builds the environment's image, passing each output line to `log` as it arrives.
    fn build_image(&self, _log: &mut dyn FnMut(String)) -> anyhow::Result<()> {
        bail!("this isolation has no image to build")
    }

    /// Unprivileged per-environment setup.
    fn prepare(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// One-time privileged setup; may show a system authentication prompt.
    fn provision(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Undoes `provision` and every grant made for `workspaces`; may prompt like `provision`.
    fn remove(&self, _workspaces: &[Workspace]) -> anyhow::Result<()> {
        Ok(())
    }

    /// Health checks of the environment itself, optionally against one project's files.
    fn doctor(&self, ws: Option<&Workspace>) -> Vec<Check>;

    /// Full path of `command` on the environment's login-shell PATH.
    fn which(&self, command: &str) -> Option<String>;

    /// Home directory inside the environment.
    fn home(&self) -> Option<PathBuf>;

    /// Makes an executable installed on the host usable inside the environment as `name`.
    fn share_host_executable(&self, _name: &str, _host_path: &Path) -> anyhow::Result<()> {
        bail!("sharing host executables is not supported by this isolation")
    }

    /// Which of `paths` (relative to the environment's home) can't be written there, e.g. because
    /// the environment provides them read-only.
    fn read_only_home_paths(&self, _paths: &[PathBuf]) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Copies files and directories, given relative to `from_home`, into the environment's home.
    fn copy_home_files(&self, _from_home: &Path, _paths: &[PathBuf]) -> anyhow::Result<()> {
        bail!("copying files is not supported by this isolation")
    }

    fn read_home_file(&self, _path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
        bail!("reading files is not supported by this isolation")
    }

    fn write_home_file(&self, _path: &Path, _data: &[u8]) -> anyhow::Result<()> {
        bail!("writing files is not supported by this isolation")
    }
}
