use super::account::*;
use super::*;
use crate::ProjectKind;
use crate::ProtectedPath;

#[test]
fn host_sign_in_keeps_the_login_in_its_folder() {
    if !AGENT_LOGIN_IN_FILE {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (config, login) = (dir.path().join("config"), dir.path().join("login"));
    let run = sign_in_launch(
        "sh",
        &writable_mounts([
            (Some(config.as_path()), crate::CLAUDE_CONFIG_ENV),
            (Some(login.as_path()), crate::CLAUDE_LOGIN_ENV),
        ])
        .unwrap(),
        None,
        r#"echo config > "$CLAUDE_CONFIG_DIR/.claude.json" && echo login > "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.credentials.json""#,
        false,
    )
    .unwrap();
    assert!(run.container.is_none());
    let status = Command::new(&run.launch.program)
        .args(&run.launch.args)
        .envs(run.launch.env.iter().map(|(k, v)| (k, v)))
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        std::fs::read_to_string(config.join(".claude.json")).unwrap(),
        "config\n"
    );
    assert_eq!(
        std::fs::read_to_string(login.join(LOGIN_FILE)).unwrap(),
        "login\n"
    );
}

#[test]
fn environments_are_replaced_when_what_they_were_made_with_changes() {
    let ws = Workspace {
        repo: "/r".into(),
        kind: ProjectKind::Git,
        worktree_root: "/w".into(),
        worktree: Some("/w/a".into()),
        agent_dirs: [
            ("claude".to_owned(), "/own".into()),
            ("codex".to_owned(), "/own-codex".into()),
        ]
        .into(),
        logins: [
            ("claude".to_owned(), "/acct".into()),
            ("codex".to_owned(), "/codex".into()),
        ]
        .into(),
        shared_folder: Some("/shared".into()),
        resources: Resources::default(),
        protected: Vec::new(),
        outdated: Outdated::Replace,
    };
    let made = MadeWith::of(&ws);
    assert_eq!(made, MadeWith::of(&ws.clone()));
    for changed in [
        Workspace {
            shared_folder: None,
            ..ws.clone()
        },
        Workspace {
            agent_dirs: [
                ("claude".to_owned(), "/own".into()),
                ("codex".to_owned(), "/own-codex-wt".into()),
            ]
            .into(),
            ..ws.clone()
        },
        Workspace {
            logins: [
                ("claude".to_owned(), "/other".into()),
                ("codex".to_owned(), "/codex".into()),
            ]
            .into(),
            ..ws.clone()
        },
        Workspace {
            logins: [
                ("claude".to_owned(), "/acct".into()),
                ("codex".to_owned(), "/codex-other".into()),
            ]
            .into(),
            ..ws.clone()
        },
        Workspace {
            logins: BTreeMap::new(),
            ..ws.clone()
        },
        Workspace {
            resources: Resources {
                cpus: None,
                memory_gb: Some(8),
            },
            ..ws.clone()
        },
    ] {
        assert_ne!(made, MadeWith::of(&changed));
    }
}

#[test]
fn resources_survive_the_mark_and_old_environments_read_as_unset() {
    for resources in [
        Resources::default(),
        Resources {
            cpus: Some(6),
            memory_gb: None,
        },
        Resources {
            cpus: Some(2),
            memory_gb: Some(16),
        },
    ] {
        assert_eq!(parse_resources_mark(&resources_mark(resources)), resources);
    }
    assert_eq!(parse_resources_mark(""), Resources::default());
}

#[test]
fn resource_args_per_engine() {
    let set = Resources {
        cpus: Some(6),
        memory_gb: Some(8),
    };
    let docker = Container::new(Engine::Docker, "i".into());
    assert_eq!(docker.resource_args(set), ["--cpus", "6", "-m", "8g"]);
    assert!(docker.resource_args(Resources::default()).is_empty());
    let apple = Container::new(Engine::Apple, "i".into());
    assert_eq!(apple.resource_args(Resources::default()), ["-m", "4g"]);
}

#[test]
fn names_are_stable_valid_and_distinct() {
    let a = sandbox_name(Path::new("/Users/me/worki/worktrees/app/feature-login"));
    let b = sandbox_name(Path::new("/Users/me/worki/worktrees/api/feature-login"));
    assert_eq!(
        a,
        sandbox_name(Path::new("/Users/me/worki/worktrees/app/feature-login"))
    );
    assert_ne!(a, b);
    assert!(a.starts_with("worki-feature-login-"));
    assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    assert!(sandbox_name(Path::new("/x/Agent Login_v2!")).starts_with("worki-agent-login-v2-"));
}

#[test]
fn mounts_keep_git_metadata_read_only() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let wt = root.path().join("wt");
    let admin = repo.join(".git/worktrees/wt");
    std::fs::create_dir_all(repo.join(".git/hooks")).unwrap();
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(&wt).unwrap();
    for f in [
        repo.join(".git/config"),
        wt.join(".git"),
        admin.join("gitdir"),
        admin.join("commondir"),
    ] {
        std::fs::write(f, "x").unwrap();
    }
    let m = mounts(&repo, &wt, Some(&admin)).unwrap();
    assert_eq!(
        m[0],
        Mount {
            path: wt.clone(),
            read_only: false
        }
    );
    assert_eq!(
        m[1],
        Mount {
            path: repo.join(".git"),
            read_only: true
        }
    );
    for rw in [
        repo.join(".git/objects"),
        repo.join(".git/refs"),
        repo.join(".git/logs"),
        admin.clone(),
    ] {
        let at = m.iter().position(|x| x.path == rw);
        assert!(
            at.is_some_and(|i| !m[i].read_only && i > 1),
            "{rw:?} not writable after .git in {m:?}"
        );
    }
    let admin_at = m.iter().position(|x| x.path == admin).unwrap();
    for ro in [
        wt.join(".git"),
        admin.join("gitdir"),
        admin.join("commondir"),
        admin.join("config.worktree"),
    ] {
        let at = m.iter().position(|x| x.path == ro);
        assert!(
            at.is_some_and(|i| m[i].read_only && i > admin_at),
            "{ro:?} not read-only over the admin folder in {m:?}"
        );
    }
    let hooks = Mount {
        path: repo.join(".git/hooks"),
        read_only: true,
    };
    assert_eq!(
        hooks.sbx_arg(),
        format!("{}:ro", repo.join(".git/hooks").display())
    );
    assert_eq!(
        hooks.volume_arg(),
        format!(
            "{}:{}:ro",
            hooks.path.display(),
            container_path(&hooks.path)
        )
    );
}

#[test]
fn pointers_keep_paths_the_container_already_reads() {
    let dir = tempfile::tempdir().unwrap();
    let pointer = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        mapped_pointer(&Mount {
            path,
            read_only: true,
        })
    };
    assert_eq!(pointer(".git", "gitdir: /r/.git/worktrees/wt\n"), None);
    assert_eq!(pointer("gitdir", "../../../../wt/.git\n"), None);
}

#[cfg(windows)]
#[test]
fn windows_paths_are_mapped_into_containers() {
    let host = Path::new(r"C:\Users\me\wt");
    assert_eq!(container_path(host), "/c/Users/me/wt");
    let mount = Mount {
        path: host.into(),
        read_only: false,
    };
    assert_eq!(mount.volume_arg(), r"C:\Users\me\wt:/c/Users/me/wt");
    assert_eq!(
        sandbox_name(host),
        sandbox_name(Path::new("C:/Users/me/wt"))
    );

    let dir = tempfile::tempdir().unwrap();
    let gitfile = dir.path().join(".git");
    std::fs::write(&gitfile, "gitdir: C:/Users/me/repo/.git/worktrees/wt\n").unwrap();
    let pointer = Mount {
        path: gitfile,
        read_only: true,
    };
    assert_eq!(
        mapped_pointer(&pointer).as_deref(),
        Some("gitdir: /c/Users/me/repo/.git/worktrees/wt\n")
    );

    let ws = Workspace {
        repo: r"C:\r".into(),
        kind: ProjectKind::Git,
        worktree_root: r"C:\w".into(),
        worktree: Some(host.into()),
        agent_dirs: [("claude".to_owned(), r"C:\worki\claude".into())].into(),
        logins: BTreeMap::new(),
        shared_folder: None,
        resources: Resources::default(),
        protected: Vec::new(),
        outdated: Outdated::Replace,
    };
    assert_eq!(
        MadeWith::of(&ws).agent_dirs["claude"],
        PathBuf::from("/c/worki/claude")
    );
}

#[test]
fn a_plain_folder_is_mounted_as_it_is() {
    let folder = PathBuf::from("/notes");
    let ws = Workspace {
        repo: folder.clone(),
        kind: ProjectKind::Folder,
        worktree_root: folder.clone(),
        worktree: Some(folder.clone()),
        agent_dirs: Default::default(),
        logins: Default::default(),
        shared_folder: None,
        resources: Default::default(),
        protected: Vec::new(),
        outdated: Outdated::Keep,
    };
    assert_eq!(
        workspace_mounts(&ws, &folder).unwrap(),
        [Mount {
            path: folder.clone(),
            read_only: false
        }]
    );
}

#[test]
fn main_checkout_mounts_protect_what_git_runs_from() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/config"), "x").unwrap();

    let m = mounts(&repo, &repo, None).unwrap();
    assert_eq!(
        m[0],
        Mount {
            path: repo.clone(),
            read_only: false
        }
    );
    assert_eq!(
        m[1],
        Mount {
            path: repo.join(".git"),
            read_only: false
        }
    );
    for ro in [
        "hooks",
        "config",
        "info",
        "modules",
        "worktrees",
        "commondir",
        "config.worktree",
    ] {
        let path = repo.join(".git").join(ro);
        assert!(path.exists(), "{ro} is created so it can be mounted");
        assert!(
            m.contains(&Mount {
                path,
                read_only: true
            }),
            "{ro} not read-only in {m:?}"
        );
    }
}

#[test]
fn main_checkout_mounts_reset_a_planted_commondir() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let commondir = repo.join(".git/commondir");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let text = |path: &Path| std::fs::read_to_string(path).unwrap();

    std::fs::write(&commondir, "../evil\n").unwrap();
    mounts(&repo, &repo, None).unwrap();
    assert_eq!(text(&commondir), ".\n");

    std::fs::remove_file(&commondir).unwrap();
    std::fs::create_dir(&commondir).unwrap();
    mounts(&repo, &repo, None).unwrap();
    assert_eq!(text(&commondir), ".\n");

    #[cfg(unix)]
    {
        let mine = root.path().join("mine");
        std::fs::write(&mine, "keep").unwrap();
        std::fs::remove_file(&commondir).unwrap();
        std::os::unix::fs::symlink(&mine, &commondir).unwrap();
        mounts(&repo, &repo, None).unwrap();
        assert!(!commondir.is_symlink());
        assert_eq!(text(&commondir), ".\n");
        assert_eq!(text(&mine), "keep");
    }
}

fn workspace(repo: &Path, worktree: &Path) -> Workspace {
    Workspace {
        repo: repo.into(),
        kind: ProjectKind::Git,
        worktree_root: "/w".into(),
        worktree: Some(worktree.into()),
        agent_dirs: BTreeMap::new(),
        logins: BTreeMap::new(),
        shared_folder: None,
        resources: Resources::default(),
        protected: Vec::new(),
        outdated: Outdated::Keep,
    }
}

#[test]
fn marks_what_an_environment_protects() {
    let root = tempfile::tempdir().unwrap();
    let ws = workspace(root.path(), root.path());
    assert_ne!(MadeWith::of(&ws).protected, "");
    let linked = Workspace {
        worktree: Some("/w/a".into()),
        ..ws.clone()
    };
    assert_eq!(MadeWith::of(&linked).protected, "");
    let husky = |ws: &Workspace| Workspace {
        protected: vec![ProtectedPath {
            path: ".husky".into(),
            is_dir: true,
        }],
        ..ws.clone()
    };
    assert_ne!(MadeWith::of(&husky(&linked)).protected, "");
    assert_ne!(
        MadeWith::of(&husky(&ws)).protected,
        MadeWith::of(&ws).protected
    );
    let folder = Workspace {
        kind: ProjectKind::Folder,
        ..ws
    };
    assert_eq!(MadeWith::of(&folder).protected, "");
}

#[test]
fn hooks_in_the_checkout_are_read_only_over_it() {
    let root = tempfile::tempdir().unwrap();
    let wt = root.path().join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let ws = Workspace {
        protected: vec![ProtectedPath {
            path: "tools/hooks".into(),
            is_dir: true,
        }],
        ..workspace(&root.path().join("repo"), &wt)
    };
    let m = workspace_mounts(&ws, &wt).unwrap();
    let at = |path: &str, read_only| {
        let path = wt.join(path);
        m.iter()
            .position(|m| m.path == path && m.read_only == read_only)
            .unwrap()
    };
    assert!(at("", false) < at("tools", false));
    assert!(at("tools", false) < at("tools/hooks", true));
}

#[test]
fn hides_what_sbx_keeps_for_itself() {
    let listed = [
        "docker.io/library/sandbox-kit-assembled:5e1f2145",
        "docker.io/docker/sandbox-templates:shell-docker",
    ];
    assert!(listed.iter().all(|t| sbx_internal(&short_image_name(t))));
    assert!(!sbx_internal("worki-selfy-claude:20261114-2039"));
}

#[test]
fn finds_the_copies_sbx_cached_of_a_snapshot() {
    let listed = parse_template_listing(
        r#"[
            {"id":"a","repository":"docker.io/library/worki-sam","tag":"1"},
            {"id":"a","repository":"docker.io/library/worki-sam","tag":"2"},
            {"id":"a","repository":"docker.io/library/sandbox-kit-assembled","tag":"03ae"},
            {"id":"a","repository":"docker.io/library/sandbox-kit-assembled","tag":"0d85"},
            {"id":"b","repository":"docker.io/library/sandbox-kit-assembled","tag":"5e1f"}
        ]"#,
    );
    assert_eq!(
        sbx_cached_copies(&listed, "a3f4"),
        ["sandbox-kit-assembled:03ae", "sandbox-kit-assembled:0d85"]
    );
    assert!(sbx_cached_copies(&listed, "c").is_empty());
}

#[test]
fn reads_the_base_of_a_sandbox() {
    let inspected = |digest: &str| {
        format!(
            r#"{{"kits":["docker.io/sbx/shell@sha256:3f46"],"image_digest":"sha256:{digest}"}}"#
        )
    };
    assert_eq!(
        parse_sbx_base(&inspected("3f46")).as_deref(),
        Some("docker.io/sbx/shell@sha256:3f46")
    );
    assert_eq!(parse_sbx_base(&inspected("a8ad")), None);
    assert_eq!(parse_sbx_base("not json"), None);
}

#[test]
fn shortens_image_names() {
    assert_eq!(
        short_image_name("docker.io/library/worki-sam:1"),
        "worki-sam:1"
    );
    assert_eq!(short_image_name("localhost/worki-sam:1"), "worki-sam:1");
    assert_eq!(short_image_name("ghcr.io/me/app:2"), "ghcr.io/me/app:2");
    assert_eq!(short_image_name("app"), "app:latest");
}

fn template(name: &str, created: Option<i64>, size: Option<u64>) -> Template {
    Template {
        name: name.into(),
        id: None,
        created,
        size,
    }
}

#[test]
fn reads_image_sizes() {
    assert_eq!(parse_size("590MB"), Some(590_000_000));
    assert_eq!(parse_size("4.02GB"), Some(4_020_000_000));
    assert_eq!(parse_size("1.1 kB"), Some(1_100));
    assert_eq!(parse_size("12B"), Some(12));
    assert_eq!(parse_size("big"), None);
}

#[test]
fn reads_template_listings() {
    assert_eq!(
        parse_template_listing(
            r#"[{"Repository":"worki-app","Tag":"1","CreatedAt":"2026-11-04T09:12:00Z"},{"tags":["a:1","b:2"]}]"#
        ),
        [
            template("worki-app:1", Some(1_793_783_520), None),
            template("a:1", None, None),
            template("b:2", None, None),
        ]
    );
    assert_eq!(
        parse_template_listing(
            r#"{"images":[{"tag":"myimage:v1.0","id":"abc","created":1700000000,"size":683901918},{"repository":"<none>","tag":"<none>"}]}"#
        ),
        [Template {
            id: Some("abc".into()),
            ..template("myimage:v1.0", Some(1_700_000_000), Some(683_901_918))
        }]
    );
    assert!(parse_template_listing("not json").is_empty());
    assert_eq!(
        parse_created("2026-11-04 10:12:00 +0100 CET"),
        Some(1_793_783_520)
    );
    assert_eq!(
        parse_created("2026-11-04 10:12:00.123456 +0100 CET"),
        Some(1_793_783_520)
    );
    assert_eq!(
        parse_created("2026-11-04T08:12:00-01:00"),
        Some(1_793_783_520)
    );
    assert_eq!(parse_created("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_created("yesterday"), None);
}

#[test]
fn network_check_flags_slow_and_failed_connections() {
    let fast = network_check(Engine::Docker, Probe::Connected(0.03)).unwrap();
    assert!(fast.ok);
    let slow = network_check(Engine::Docker, Probe::Connected(5.03)).unwrap();
    assert!(!slow.ok);
    assert!(slow.label.contains("5.0 s"), "{}", slow.label);
    assert!(slow.detail.unwrap().contains("time out"));
    let failed = network_check(Engine::Podman, Probe::Failed("timed out".into())).unwrap();
    assert!(!failed.ok && failed.detail.as_deref() == Some("timed out"));
    assert_eq!(network_check(Engine::Podman, Probe::Skipped), None);
}

#[test]
fn exec_passes_env_by_name_only() {
    let req = LaunchRequest {
        cwd: "/Users/me/wt".into(),
        command: Some("exec claude".into()),
        interactive: true,
        stdin: false,
        env: vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-secret".into())],
        session: None,
    };
    let args = exec_args("worki-wt-abc123", &req);
    assert_eq!(
        args,
        [
            "exec",
            "-it",
            "-w",
            "/Users/me/wt",
            "-e",
            "IS_SANDBOX=1",
            "-e",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "worki-wt-abc123",
            "bash",
            "-lc",
            "exec claude"
        ]
    );
    assert!(!args.iter().any(|a| a.contains("sk-secret")));
    let script = LaunchRequest {
        interactive: false,
        stdin: false,
        command: Some("pnpm i".into()),
        ..req
    };
    assert_eq!(
        &exec_args("n", &script)[..3],
        ["exec", "-w", "/Users/me/wt"]
    );
}

#[test]
fn streams_output_lines_and_reports_failures() {
    let mut lines = Vec::new();
    stream_lines(&mut crate::os::sh_c("echo one; echo two >&2"), &mut |l| {
        lines.push(l)
    })
    .unwrap();
    lines.sort();
    assert_eq!(lines, ["one", "two"]);
    let err = stream_lines(&mut crate::os::sh_c("echo boom >&2; exit 3"), &mut |_| {}).unwrap_err();
    assert!(err.to_string().contains("boom"));
}

#[test]
fn parses_sbx_listing() {
    let json = r#"{"sandboxes":[{"name":"worki-a-1","status":"running","workspaces":["/a","/a/.git/hooks:ro"]},{"name":"claude-sam","status":"stopped"}]}"#;
    let l = parse_sbx_listing(json).unwrap();
    assert_eq!(
        l[0],
        Listed {
            name: "worki-a-1".into(),
            running: true,
            workdir: Some("/a".into())
        }
    );
    assert!(!l[1].running);
    assert!(parse_sbx_listing("{}").unwrap().is_empty());
    let list = r#"[{"name":"worki-sam-ec91ee","status":"stopped","workspaces":["/w"]}]"#;
    assert_eq!(
        parse_sbx_listing(list).unwrap(),
        [Listed {
            name: "worki-sam-ec91ee".into(),
            running: false,
            workdir: Some("/w".into()),
        }]
    );
    assert!(parse_sbx_listing("[]").unwrap().is_empty());
    assert!(parse_sbx_listing(r#"{"items":[]}"#).is_err());
    assert!(parse_sbx_listing(r#"[{"id":"x"}]"#).is_err());
}

/// Against the installed sbx: `cargo test -p worki-isolation sbx_is_compatible -- --ignored`.
#[test]
#[ignore]
fn sbx_is_compatible() {
    let check = Container::new(Engine::Sbx, SANDBOX_KIT.into()).sbx_compatibility();
    assert!(check.ok, "{:?}: {:?}", check.label, check.detail);
}

#[test]
fn finds_flags_missing_from_help() {
    let help =
        "Flags:\n      --name string   Name\n  -t, --template string   Image\n      --pull=missing";
    assert_eq!(
        missing_flags(help, &["--name", "--template", "--pull", "-q"]),
        ["-q"]
    );
    assert_eq!(missing_flags(help, &["--nam"]), ["--nam"]);
}

#[test]
fn recognizes_a_missing_network_policy() {
    assert!(policy_missing(
        "creating the sandbox failed: error: global network policy has not been initialized\n  try: sbx policy init <allow-all|balanced|deny-all>"
    ));
    assert!(!policy_missing("creating the sandbox failed: unknown flag"));
}

#[test]
fn recognizes_an_existing_environment() {
    let sbx = anyhow::anyhow!("creating the sandbox failed: error: sandbox 'worki-sam-ec91ee' already exists; connect to the existing sandbox");
    let docker = anyhow::anyhow!("creating the container failed: Conflict. The container name \"/worki-a\" is already in use by container \"abc\"");
    assert!(already_exists(&sbx) && already_exists(&docker));
    assert!(!already_exists(&anyhow::anyhow!(
        "creating the sandbox failed: unknown flag: -q"
    )));
}

#[test]
fn parses_docker_and_podman_listings() {
    let docker = r#"{"Names":"worki-a-1","State":"running","Labels":"worki.workdir=/w/a,other=x"}
{"Names":"worki-b-2","State":"exited","Labels":""}"#;
    let d = parse_ps_listing(docker).unwrap();
    assert_eq!(
        d[0],
        Listed {
            name: "worki-a-1".into(),
            running: true,
            workdir: Some("/w/a".into())
        }
    );
    assert_eq!(
        d[1],
        Listed {
            name: "worki-b-2".into(),
            running: false,
            workdir: None
        }
    );

    let podman = r#"[{"Names":["worki-a-1"],"State":"running","Labels":{"worki.workdir":"/w/a"}}]"#;
    assert_eq!(
        parse_ps_listing(podman).unwrap()[0].workdir,
        Some("/w/a".into())
    );
    assert!(parse_ps_listing("").unwrap().is_empty());
    assert!(parse_ps_listing("[]").unwrap().is_empty());
}

#[test]
fn parses_apple_container_listings() {
    let current = r#"[
  {"id":"worki-a-1","configuration":{"id":"worki-a-1","labels":{"worki.workdir":"/w/a"}},"status":{"state":"running","networks":[]}},
  {"id":"worki-b-2","configuration":{"id":"worki-b-2","labels":{}},"status":{"state":"stopped","networks":[]}}
]"#;
    assert_eq!(
        parse_apple_listing(current).unwrap(),
        vec![
            Listed {
                name: "worki-a-1".into(),
                running: true,
                workdir: Some("/w/a".into())
            },
            Listed {
                name: "worki-b-2".into(),
                running: false,
                workdir: None
            },
        ]
    );

    let older = r#"[{"configuration":{"id":"worki-c-3","labels":{"worki.workdir":"/w/c"}},"status":"running"}]"#;
    assert!(parse_apple_listing(older).unwrap()[0].running);
    assert!(parse_apple_listing("").unwrap().is_empty());
    assert!(parse_apple_listing("[]").unwrap().is_empty());
}

#[test]
fn parses_apple_image_listings() {
    let json = r#"[
  {"id":"abc","configuration":{"name":"docker.io/library/worki-agent:1","creationDate":"2026-11-04T10:12:00Z","descriptor":{}},"variants":[{"size":1000},{"size":500}]},
  {"id":"def","configuration":{"name":"worki-snap:1","creationDate":815054400,"descriptor":{}},"variants":[]}
]"#;
    let images = parse_apple_image_listing(json);
    assert_eq!(images[0].name, "docker.io/library/worki-agent:1");
    assert_eq!(images[0].created, parse_created("2026-11-04T10:12:00Z"));
    assert_eq!(images[0].size, Some(1500));
    assert_eq!(images[1].created, Some(815_054_400 + 978_307_200));
    assert_eq!(images[1].size, None);
    assert!(parse_apple_image_listing("not json").is_empty());
}

#[test]
fn an_engine_finds_the_programs_installed_next_to_it() {
    let path = path_for(Path::new("/engine/bin/docker")).unwrap();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    assert_eq!(dirs[0], Path::new("/engine/bin"));
    for dir in PROGRAM_DIRS {
        assert!(dirs.contains(&PathBuf::from(dir)), "{dir}");
    }
}
