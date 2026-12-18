use super::*;

impl Container {
    /// Whether sbx has its global network policy, which it needs before creating a sandbox. Only
    /// sbx saying so counts as missing, so an unexpected answer doesn't block anything.
    pub(super) fn sbx_policy_set(&self) -> bool {
        let Ok(mut cmd) = self.command() else {
            return true;
        };
        match cmd.args(["--no-input", "policy", "ls"]).traced().output() {
            Ok(out) if !out.status.success() => !policy_missing(&format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )),
            _ => true,
        }
    }

    /// Whether the installed sbx still offers the commands and flags worki uses, and prints a
    /// sandbox list worki can read.
    pub(super) fn sbx_compatibility(&self) -> Check {
        let version = self
            .checked(["version"], "asking sbx for its version")
            .ok()
            .and_then(|v| v.split_whitespace().nth(2).map(str::to_owned))
            .unwrap_or_else(|| "sbx".into());
        let mut problems = Vec::new();
        for (command, flags) in SBX_USES {
            let mut args = command.to_vec();
            args.push("--help");
            match self
                .command()
                .and_then(|mut c| Ok(c.args(&args).traced().output()?))
            {
                Ok(out) if out.status.success() => {
                    let help = String::from_utf8_lossy(&out.stdout);
                    let missing = missing_flags(&help, flags);
                    if !missing.is_empty() {
                        problems.push(format!(
                            "`sbx {}` has no {}",
                            command.join(" "),
                            missing.join(", ")
                        ));
                    }
                }
                _ => problems.push(format!("`sbx {}` is gone", command.join(" "))),
            }
        }
        if let Err(e) = self
            .checked(["ls", "--json"], "listing sandboxes")
            .and_then(|json| parse_sbx_listing(&json))
        {
            problems.push(format!("{e:#}"));
        }
        let check = Check::new(
            "compatible",
            problems.is_empty(),
            format!("worki works with {version}"),
            format!("{version} changed in ways worki doesn't handle yet"),
        );
        if problems.is_empty() {
            check
        } else {
            check.detail(format!(
                "{}. Creating or starting sandboxes may fail; look for a worki update, or go back to an earlier sbx.",
                problems.join("; ")
            ))
        }
    }

    /// Times a TLS connection to Anthropic's API from a throwaway container of the image.
    pub(super) fn probe_network(&self) -> Probe {
        let script = format!(
            "command -v curl >/dev/null || exit 127; curl -sS -m {PROBE_TIMEOUT_SECS} -o /dev/null -w '%{{time_appconnect}}' https://{PROBE_HOST}"
        );
        let out = self.command().and_then(|mut c| {
            Ok(c.args([
                "run",
                "--rm",
                "--entrypoint",
                "sh",
                &self.image,
                "-c",
                &script,
            ])
            .traced()
            .output()?)
        });
        match out {
            Ok(o) if o.status.code() == Some(127) => Probe::Skipped,
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse()
                .map_or(Probe::Skipped, Probe::Connected),
            Ok(o) => Probe::Failed(stderr_text(&o)),
            Err(e) => Probe::Failed(format!("{e:#}")),
        }
    }

    pub(super) fn image_present(&self) -> bool {
        self.engine == Engine::Sbx
            || self.command().is_ok_and(|mut c| {
                c.args(["image", "inspect", &self.image])
                    .traced()
                    .output()
                    .is_ok_and(|o| o.status.success())
            })
    }

    /// `container system status --format json`, when the services run.
    pub(super) fn apple_status(&self) -> Option<Value> {
        let out = self
            .checked(
                ["system", "status", "--format", "json"],
                "checking the services",
            )
            .ok()?;
        Some(serde_json::from_str(&out).unwrap_or(Value::Null))
    }

    /// Rootless Docker maps root in a container to the user who runs it.
    pub(super) fn docker_rootless(&self) -> bool {
        self.checked(
            ["info", "--format", "{{json .SecurityOptions}}"],
            "docker info",
        )
        .is_ok_and(|out| out.contains("rootless"))
    }

    pub(super) fn engine_running(&self) -> bool {
        let Ok(mut cmd) = self.command() else {
            return false;
        };
        match self.engine {
            Engine::Sbx => cmd
                .args(["daemon", "status"])
                .traced()
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("running")),
            Engine::Apple => self.apple_status().is_some(),
            _ => cmd
                .arg("info")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .traced()
                .status()
                .is_ok_and(|s| s.success()),
        }
    }
}

/// Apple's services run without a kernel, but no container can boot until one is set: a
/// `default.kernel-<arch>` link in the app root's `kernels` folder. A status without the app
/// root counts as installed, so an unexpected answer doesn't block anything.
pub(super) fn apple_kernel_installed(status: &Value) -> bool {
    let Some(root) = status["paths"]["appRoot"].as_str() else {
        return true;
    };
    Path::new(root)
        .join("kernels")
        .join(format!("default.kernel-{}", apple_arch()))
        .exists()
}

pub(super) fn apple_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "amd64"
    } else {
        "arm64"
    }
}

pub(super) const PROBE_HOST: &str = "api.anthropic.com";
pub(super) const PROBE_TIMEOUT_SECS: u32 = 12;
/// Claude Code gives up on a connection after 10 seconds and makes several in a row.
pub(super) const SLOW_SECS: f64 = 2.0;

#[derive(Debug, PartialEq)]
pub(super) enum Probe {
    Connected(f64),
    Failed(String),
    /// The image has no curl to measure with.
    Skipped,
}

pub(super) fn network_check(engine: Engine, probe: Probe) -> Option<Check> {
    let check = match probe {
        Probe::Skipped => return None,
        Probe::Connected(secs) if secs < SLOW_SECS => Check::new(
            "network",
            true,
            format!("Containers reach {PROBE_HOST} quickly"),
            "",
        )
        .detail(format!("Secure connection in {secs:.2} s")),
        Probe::Connected(secs) => Check::new(
            "network",
            false,
            "",
            format!("Connections from containers are slow ({secs:.1} s to {PROBE_HOST})"),
        )
        .detail(match engine {
            Engine::Docker if MACOS => "Agents time out like this. Docker Desktop is probably waiting on your Mac's automatic proxy discovery: in Docker Desktop → Settings → Resources → Proxies, turn on Manual proxy configuration and leave the fields empty.".to_string(),
            _ => format!("Agents time out like this. Check the {} network and proxy settings.", engine.display()),
        }),
        Probe::Failed(error) => Check::new(
            "network",
            false,
            "",
            format!("Containers can't reach {PROBE_HOST}"),
        )
        .detail(error),
    };
    Some(check)
}

impl Container {
    #[allow(clippy::too_many_lines)]
    pub(super) fn checks(&self) -> Vec<Check> {
        let mut checks = Vec::new();
        let engine = self.engine.display();
        let binary = self.engine.binary();
        checks.push(
            Check::new(
                "engine",
                binary.is_ok(),
                format!("{engine} is installed"),
                format!("{engine} is not installed"),
            )
            .detail(match &binary {
                Ok(path) => path.display().to_string(),
                Err(_) => self.engine.install_hint().into(),
            }),
        );
        if binary.is_err() {
            return checks;
        }
        let apple_status = (self.engine == Engine::Apple)
            .then(|| self.apple_status())
            .flatten();
        let running = match self.engine {
            Engine::Apple => apple_status.is_some(),
            _ => self.engine_running(),
        };
        let what = self.engine.service();
        let mut check = Check::new(
            "running",
            running,
            format!("{what} is running"),
            format!("{what} is not running"),
        );
        if self.engine == Engine::Docker && !running {
            check = check.detail(format!("{}.", START_DOCKER));
        } else {
            check = check.fix_if_failed(Fix::Provision);
        }
        checks.push(check);
        if !running {
            return checks;
        }
        if self.engine == Engine::Docker && !ENGINES_IN_VM {
            checks.push(
                Check::new(
                    "rootless",
                    self.docker_rootless(),
                    "Docker runs rootless",
                    "Docker runs as root",
                )
                .detail(
                    "Agents run as root in their containers. With Docker running as root, the files \
                     they write in your worktrees belong to root. Use Docker in rootless mode \
                     (https://docs.docker.com/engine/security/rootless/) or Podman.",
                ),
            );
        }
        if self.engine == Engine::Sbx {
            checks.push(
                Check::new(
                    "policy",
                    self.sbx_policy_set(),
                    "A network policy is set up for sandboxes",
                    "No network policy is set up for sandboxes",
                )
                .detail(
                    "sbx needs one before the first sandbox. Set up applies sbx's recommended balanced policy \
                     (AI services and package registries). For another, run `sbx policy init allow-all` or \
                     `sbx policy init deny-all` in a terminal.",
                )
                .fix_if_failed(Fix::Provision),
            );
            checks.push(self.sbx_compatibility());
        }
        if let Some(status) = &apple_status {
            checks.push(
                Check::new(
                    "kernel",
                    apple_kernel_installed(status),
                    "A Linux kernel is installed for containers",
                    "No Linux kernel is installed for containers",
                )
                .detail(
                    "Containers can't start without one. Set up installs Apple's recommended kernel, \
                     like `container system kernel set --recommended`.",
                )
                .fix_if_failed(Fix::Provision),
            );
        }
        if self.engine != Engine::Sbx {
            let present = self.image_present();
            let mut check = Check::new(
                "image",
                present,
                format!("Image {} is available", self.image),
                format!("Image {} is not available", self.image),
            );
            if self.image == DEFAULT_CONTAINER_IMAGE {
                check = check
                    .detail("worki's agent image: Alpine with git, gh, ripgrep and Claude Code. Building takes a minute or two.")
                    .fix_if_failed(Fix::BuildImage);
            } else if !present {
                let pull = match self.engine {
                    Engine::Apple => "image pull",
                    _ => "pull",
                };
                check = check.detail(format!(
                    "Pull it with `{} {pull} {}`.",
                    self.engine.program(),
                    self.image
                ));
            }
            checks.push(check);
            if present {
                checks.extend(network_check(self.engine, self.probe_network()));
            }
        }
        let count = self.list().map(|l| l.len()).unwrap_or(0);
        checks.push(
            Check::new(
                "environments",
                true,
                format!("{count} worki {}(s)", self.engine.noun()),
                "",
            )
            .detail(format!(
                "One per worktree, created from `{}` on first use.",
                self.image
            )),
        );
        checks
    }
}
