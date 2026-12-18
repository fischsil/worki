use super::*;

#[test]
fn claude_code_comes_first_where_environments_recorded_it_first() {
    assert_eq!(BUILT_IN_AGENTS[0].executable, "claude");
}

#[test]
#[cfg(unix)]
fn links_agent_folders_the_agent_cant_be_told_in_place_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (home, agy) = (dir.path().join("home"), dir.path().join("agy"));
    let own = home.join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("settings.json"), "{}").unwrap();
    std::fs::create_dir_all(&agy).unwrap();
    for _ in 0..2 {
        let status = Command::new("sh")
            .args(["-c", &link_agent_dir_script("agy").unwrap()])
            .env("HOME", &home)
            .env("WORKI_AGY_DIR", &agy)
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert_eq!(std::fs::read_link(&own).unwrap(), agy);
    assert!(!agy.join("antigravity-cli").exists());
    assert!(link_agent_dir_script("codex").is_none());
}

#[test]
fn sandbox_template_is_optional_and_validated() {
    let old: Isolation =
        serde_json::from_str(r#"{"kind":"dockerSandbox","image":"claude"}"#).unwrap();
    assert_eq!(old, Isolation::DockerSandbox { template: None });
    let saved = Isolation::DockerSandbox {
        template: Some("worki-app:20261109-1200".into()),
    };
    assert_eq!(saved.validate().is_ok(), os::DOCKER_SANDBOXES);
    assert!(Isolation::DockerSandbox {
        template: Some("--privileged".into()),
    }
    .validate()
    .is_err());
}

#[test]
fn reads_legacy_run_as_values() {
    let p: ProjectIsolation = serde_json::from_str(r#"{"kind":"user","user":"_worki_x"}"#).unwrap();
    assert_eq!(
        p,
        ProjectIsolation::MacUser {
            user: "_worki_x".into()
        }
    );
    let p: ProjectIsolation = serde_json::from_str(r#"{"kind":"me"}"#).unwrap();
    assert_eq!(p, ProjectIsolation::None);
    let p: ProjectIsolation = serde_json::from_str(r#"{"kind":"inherit"}"#).unwrap();
    assert_eq!(
        p.resolve(&Isolation::MacUser {
            user: "_worki".into()
        })
        .label(),
        "_worki"
    );
}

#[test]
fn validates_user_names() {
    if !os::USER_ISOLATION {
        return;
    }
    let user = |u: &str| Isolation::MacUser { user: u.into() };
    assert!(user("_worki").validate().is_ok());
    assert!(user("_worki_my.app-2").validate().is_ok());
    for bad in ["", "-n", "a b", "x;rm", "a,b"] {
        assert!(user(bad).validate().is_err(), "{bad}");
    }
}

#[test]
fn refuses_apple_containers_where_they_cant_run() {
    if os::APPLE_CONTAINERS {
        return;
    }
    assert!(Isolation::AppleContainer {
        image: "alpine:3".into()
    }
    .validate()
    .is_err());
}

#[test]
fn rejects_escaping_paths() {
    assert!(ensure_relative(Path::new(".claude/settings.json")).is_ok());
    for bad in ["", "/etc/passwd", "../x", ".claude/../../x", "./x"] {
        assert!(ensure_relative(Path::new(bad)).is_err(), "{bad}");
    }
}

#[test]
fn validates_container_images() {
    let docker = |i: &str| Isolation::Docker { image: i.into() };
    for ok in ["worki-agent:1", "ghcr.io/org/img:tag", "node@sha256:abc"] {
        assert!(docker(ok).validate().is_ok(), "{ok}");
    }
    for bad in ["", "-it", "img; rm", "img name"] {
        assert!(docker(bad).validate().is_err(), "{bad}");
    }
    let p: ProjectIsolation =
        serde_json::from_str(r#"{"kind":"podman","image":"worki-agent:1"}"#).unwrap();
    assert_eq!(p.resolve(&Isolation::None).scope_key(), "podman");
}

#[test]
fn serializes_tagged() {
    let json = serde_json::to_string(&Isolation::MacUser {
        user: "_worki".into(),
    })
    .unwrap();
    assert_eq!(json, r#"{"kind":"macUser","user":"_worki"}"#);
}
