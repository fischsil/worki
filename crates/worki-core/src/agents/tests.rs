use super::*;

#[test]
fn starts_the_project_folder_from_the_account_once() {
    let root = tempfile::tempdir().unwrap();
    let (account, own) = (root.path().join("account"), root.path().join("own"));
    let write = |p: PathBuf, text: &str| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(account.join("skills/review/SKILL.md"), "review");
    write(account.join("settings.json"), r#"{"model":"opus"}"#);
    write(account.join(".credentials.json"), "secret");
    write(account.join("projects/-r-sam/memory/MEMORY.md"), "sam");
    write(account.join("projects/-w-sam-feat/1.jsonl"), "feat");
    write(
        account.join("projects/-r-sam2/memory/MEMORY.md"),
        "other repo",
    );
    write(account.join("projects/-r-other/1.jsonl"), "other");

    start_claude_dir(
        &own,
        Some(&account),
        &[Path::new("/r/sam"), Path::new("/w/sam")],
    )
    .unwrap();
    let read = |p: &str| std::fs::read_to_string(own.join(p)).unwrap();
    assert_eq!(read("settings.json"), r#"{"model":"opus"}"#);
    assert_eq!(read("skills/review/SKILL.md"), "review");
    assert_eq!(read("projects/-r-sam/memory/MEMORY.md"), "sam");
    assert_eq!(read("projects/-w-sam-feat/1.jsonl"), "feat");
    assert!(!own.join("projects/-r-sam2").exists());
    assert!(!own.join("projects/-r-other").exists());
    assert!(!own.join(".credentials.json").exists());

    std::fs::remove_file(own.join("settings.json")).unwrap();
    start_claude_dir(&own, Some(&account), &[Path::new("/r/sam")]).unwrap();
    assert!(!own.join("settings.json").exists());
}

#[test]
fn tidying_an_account_hands_its_files_to_its_projects_first() {
    let root = tempfile::tempdir().unwrap();
    let (account, own) = (root.path().join("account"), root.path().join("own"));
    let write = |p: PathBuf, text: &str| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(account.join(".credentials.json"), "login");
    write(
        account.join(".claude.json"),
        r#"{"oauthAccount":{"emailAddress":"a@b.c"},"userID":"u1","projects":{"/r/sam":{}}}"#,
    );
    write(account.join("settings.json"), "account");
    write(account.join("plugins/p/plugin.json"), "plugin");
    write(account.join("projects/-r-sam/1.jsonl"), "history");
    write(account.join("projects/-r-gone/1.jsonl"), "removed project");
    write(account.join("cache/x"), "cache");
    write(own.join("settings.json"), "project");
    write(own.join(STARTED), "");

    let projects = [(own.clone(), vec![Path::new("/r/sam")])];
    tidy_account_dir(&account, &projects).unwrap();

    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(own.join("settings.json")), "project");
    assert_eq!(read(own.join("plugins/p/plugin.json")), "plugin");
    assert_eq!(read(own.join("projects/-r-sam/1.jsonl")), "history");
    assert_eq!(read(account.join("login/.credentials.json")), "login");
    let mut left: Vec<String> = std::fs::read_dir(&account)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, [TIDIED, "login"]);
    let identity: Value =
        serde_json::from_str(&read(account.join("login").join(IDENTITY))).unwrap();
    assert_eq!(identity["oauthAccount"]["emailAddress"], "a@b.c");
    assert_eq!(identity["userID"], "u1");
    assert!(identity["projects"].is_null());

    write(account.join("settings.json"), "written by a later sign-in");
    tidy_account_dir(&account, &projects).unwrap();
    assert!(account.join("settings.json").exists(), "only once");
}

fn claude_json(dir: &Path, identity: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join(".claude.json"),
        format!(r#"{{"oauthAccount":{{"emailAddress":"{identity}"}},"numStartups":1}}"#),
    )
    .unwrap();
}

fn email(dir: &Path) -> Value {
    read_claude_json(dir)["oauthAccount"]["emailAddress"].clone()
}

#[test]
fn a_sign_in_keeps_who_it_is_beside_the_login() {
    let root = tempfile::tempdir().unwrap();
    let (login, scratch) = (root.path().join("login"), root.path().join("scratch"));
    claude_json(&scratch, "a@b.c");
    keep_login_identity(&login, &scratch).unwrap();
    assert_eq!(
        stored_identity(&login).map(Value::Object),
        Some(serde_json::json!({"oauthAccount":{"emailAddress":"a@b.c"}}))
    );
}

#[test]
fn a_folder_left_from_another_account_gets_the_logins_identity_back() {
    let root = tempfile::tempdir().unwrap();
    let (login, project) = (root.path().join("login"), root.path().join("project"));
    claude_json(&root.path().join("first"), "mine@b.c");
    keep_login_identity(&login, &root.path().join("first")).unwrap();
    claude_json(&project, "other@b.c");
    copy_login_identity(&login, &project).unwrap();
    assert_eq!(email(&project), "mine@b.c");
    assert_eq!(
        stored_identity(&login).unwrap()["oauthAccount"]["emailAddress"],
        "mine@b.c"
    );
}

#[test]
fn a_login_of_another_organization_is_told_apart() {
    let root = tempfile::tempdir().unwrap();
    let (login, scratch) = (root.path().join("login"), root.path().join("scratch"));
    write_claude_json(
        &scratch,
        &serde_json::json!({"oauthAccount":{"emailAddress":"me@home.org","organizationUuid":"home"}}),
    )
    .unwrap();
    keep_login_identity(&login, &scratch).unwrap();
    let profile = |org: &str| serde_json::json!({"account":{"email":"me@work.org"},"organization":{"uuid":org}});
    assert_eq!(foreign_login(&login, &profile("home")), None);
    assert_eq!(
        foreign_login(&login, &profile("work")).as_deref(),
        Some("me@work.org")
    );
    assert_eq!(foreign_login(&login, &Value::Null), None);
}

#[test]
fn the_identity_moves_in_beside_the_login() {
    let root = tempfile::tempdir().unwrap();
    let account = root.path().join("account");
    claude_json(&account, "a@b.c");
    std::fs::write(account.join(TIDIED), "").unwrap();
    let login = account_login_dir(&account).unwrap();
    assert_eq!(
        stored_identity(&login).unwrap()["oauthAccount"]["emailAddress"],
        "a@b.c"
    );
    assert!(!account.join(".claude.json").exists());
}

#[test]
fn a_worktree_starts_from_the_project_not_the_account() {
    let root = tempfile::tempdir().unwrap();
    let (account, project, worktree) = (
        root.path().join("account"),
        root.path().join("project"),
        root.path().join("worktree"),
    );
    std::fs::create_dir_all(&account).unwrap();
    std::fs::write(account.join("CLAUDE.md"), "account").unwrap();
    start_claude_dir(&project, Some(&account), &[]).unwrap();
    std::fs::write(project.join("CLAUDE.md"), "project").unwrap();

    start_claude_dir(&worktree, Some(&project), &[]).unwrap();
    assert_eq!(
        std::fs::read_to_string(worktree.join("CLAUDE.md")).unwrap(),
        "project"
    );
    std::fs::write(worktree.join("CLAUDE.md"), "worktree").unwrap();
    assert_eq!(
        std::fs::read_to_string(project.join("CLAUDE.md")).unwrap(),
        "project"
    );
}

#[test]
fn copies_who_the_login_is_into_a_project() {
    let root = tempfile::tempdir().unwrap();
    let (login, own) = (root.path().join("login"), root.path().join("own"));
    claude_json(&root.path().join("signed-in"), "a@b.c");
    keep_login_identity(&login, &root.path().join("signed-in")).unwrap();
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(
        own.join(".claude.json"),
        r#"{"hasCompletedOnboarding":true}"#,
    )
    .unwrap();
    copy_login_identity(&login, &own).unwrap();
    assert_eq!(email(&own), "a@b.c");
    assert_eq!(read_claude_json(&own)["hasCompletedOnboarding"], true);
}

#[test]
fn leaves_scripts_and_restrictions_out_of_the_import() {
    let mut settings: JsonObject = serde_json::from_str(
        r#"{"model":"opus","hooks":{"Stop":[]},"statusLine":{"command":"x"},
        "sandbox":{"allowUnsandboxedCommands":false},
        "permissions":{"defaultMode":"auto","allow":["Bash(ls)"],"deny":["Read(.env)"]}}"#,
    )
    .unwrap();
    for path in NOT_IMPORTED {
        remove_path(&mut settings, path);
    }
    assert_eq!(
        Value::from(settings),
        serde_json::json!({
            "model": "opus",
            "permissions": {"defaultMode": "auto", "allow": ["Bash(ls)"]}
        })
    );
}

#[test]
fn finds_token_between_escape_codes() {
    let out = "\x1b[32m✓ Token created\x1b[0m\r\n\x1b]8;;https://x\x07link\x1b]8;;\x07\r\nsk-ant-oat01-AbC_d-123456789012345678\x1b[0m\r\n";
    assert_eq!(
        find_claude_token(out).as_deref(),
        Some("sk-ant-oat01-AbC_d-123456789012345678")
    );
    assert_eq!(find_claude_token("no token here"), None);
}

#[test]
fn trusts_the_worktree_in_each_agents_config() {
    let wt = Path::new("/Users/me/worki/worktrees/app/fix");
    let claude = trusted_claude_json(r#"{"projects":{"/other":{}},"theme":"dark"}"#, wt)
        .unwrap()
        .unwrap();
    let json: Value = serde_json::from_str(&claude).unwrap();
    assert_eq!(
        json["projects"][wt.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );
    assert_eq!(json["theme"], "dark");
    assert_eq!(trusted_claude_json(&claude, wt).unwrap(), None);

    let codex = trusted_codex_config("model = \"o3\"\n", wt)
        .unwrap()
        .unwrap();
    let config: toml::Table = toml::from_str(&codex).unwrap();
    assert_eq!(config["model"].as_str(), Some("o3"));
    assert_eq!(
        config["projects"][wt.to_str().unwrap()]["trust_level"].as_str(),
        Some("trusted")
    );
    assert_eq!(trusted_codex_config(&codex, wt).unwrap(), None);
}

#[test]
fn trusts_a_codex_project_whose_path_has_quotes() {
    for wt in [
        Path::new("/Users/me/say \"hi\"/wt"),
        Path::new("/Users/me/both'and\"q/wt"),
    ] {
        let updated = trusted_codex_config("model = \"o3\"\n", wt)
            .unwrap()
            .unwrap();
        let doc: toml::Table = updated.parse().unwrap();
        assert_eq!(
            doc["projects"][wt.to_str().unwrap()]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(trusted_codex_config(&updated, wt).unwrap(), None);
    }

    let wt = Path::new("/Users/me/say \"hi\"/wt");
    let escaped = "[projects.\"/Users/me/say \\\"hi\\\"/wt\"]\ntrust_level = \"trusted\"\n";
    assert_eq!(trusted_codex_config(escaped, wt).unwrap(), None);
}

#[test]
fn trusts_a_codex_project_once_even_when_its_config_is_broken() {
    let wt = Path::new("/wt");
    let updated = trusted_codex_config("model = \n", wt).unwrap().unwrap();
    assert!(updated.parse::<toml::Table>().is_err());
    assert_eq!(trusted_codex_config(&updated, wt).unwrap(), None);
}

#[test]
fn trusts_grok_worktrees_and_their_main_checkout() {
    let (repo, wt) = (Path::new("/repo"), Path::new("/wt"));
    let current = "[folders.\"/other\"]\ntrusted = false\n";
    let updated = trusted_grok_folders(current, &[wt, repo]).unwrap().unwrap();
    let doc: toml::Table = updated.parse().unwrap();
    let trusted = |p: &str| doc["folders"][p]["trusted"].as_bool();
    assert_eq!(trusted("/other"), Some(false));
    assert_eq!(trusted("/wt"), Some(true));
    assert_eq!(trusted("/repo"), Some(true));
    assert_eq!(trusted_grok_folders(&updated, &[wt, repo]).unwrap(), None);
}

#[test]
fn reads_who_a_grok_login_is() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("auth.json");
    std::fs::write(
        &file,
        r#"{"grok.com":{"key":"k","email":"me@example.com"}}"#,
    )
    .unwrap();
    let grok = BuiltInAgent::of("grok").unwrap();
    assert_eq!(login_email(grok, &file).as_deref(), Some("me@example.com"));
}

#[test]
fn trusts_worktrees_in_antigravity_settings() {
    let wt = Path::new("/w/feature");
    let settings =
        trusted_antigravity_workspaces(r#"{"theme":"dark","trustedWorkspaces":["/other"]}"#, wt)
            .unwrap()
            .unwrap();
    let json: Value = serde_json::from_str(&settings).unwrap();
    assert_eq!(json["theme"], "dark");
    assert_eq!(
        json["trustedWorkspaces"],
        serde_json::json!(["/other", "/w/feature"])
    );
    assert_eq!(trusted_antigravity_workspaces(&settings, wt).unwrap(), None);
    assert!(trusted_antigravity_workspaces("", wt).unwrap().is_some());
}

#[test]
fn links_the_login_file_in_an_agents_folder_to_the_accounts() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, a, b) = (
        tmp.path().join("codex"),
        tmp.path().join("a"),
        tmp.path().join("b"),
    );
    let link = dir.join("auth.json");
    link_login(&dir, "auth.json", Some(&a)).unwrap();
    assert_eq!(std::fs::read_link(&link).unwrap(), a.join("auth.json"));
    link_login(&dir, "auth.json", Some(&a)).unwrap();
    link_login(&dir, "auth.json", Some(&b)).unwrap();
    assert_eq!(std::fs::read_link(&link).unwrap(), b.join("auth.json"));
    link_login(&dir, "auth.json", None).unwrap();
    assert!(std::fs::symlink_metadata(&link).is_err());
    std::fs::write(&link, "own").unwrap();
    link_login(&dir, "auth.json", None).unwrap();
    assert_eq!(std::fs::read_to_string(&link).unwrap(), "own");
    link_login(&dir, "auth.json", Some(&a)).unwrap();
    assert_eq!(std::fs::read_link(&link).unwrap(), a.join("auth.json"));
}

#[test]
fn mirrors_the_home_folder_but_for_the_agents_own_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, fake, dir) = (
        tmp.path().join("home"),
        tmp.path().join("fake"),
        tmp.path().join("agy"),
    );
    std::fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
    std::fs::create_dir_all(home.join(".gemini/config")).unwrap();
    std::fs::write(home.join(".gitconfig"), "").unwrap();
    std::fs::write(home.join(".old"), "").unwrap();
    let rel = ".gemini/antigravity-cli";
    mirror_home(&fake, &home, rel, &dir).unwrap();
    std::fs::remove_file(home.join(".old")).unwrap();
    mirror_home(&fake, &home, rel, &dir).unwrap();
    assert_eq!(
        std::fs::read_link(fake.join(".gitconfig")).unwrap(),
        home.join(".gitconfig")
    );
    assert_eq!(
        std::fs::read_link(fake.join(".gemini/config")).unwrap(),
        home.join(".gemini/config")
    );
    assert!(!fake.join(".gemini").is_symlink());
    assert_eq!(std::fs::read_link(fake.join(rel)).unwrap(), dir);
    assert!(std::fs::symlink_metadata(fake.join(".old")).is_err());
}

#[test]
fn starts_the_mac_codex_folder_from_the_home_config_with_a_file_login() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, dir) = (tmp.path().join("home"), tmp.path().join("codex"));
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::write(home.join(".codex/config.toml"), "model = \"o4\"\n").unwrap();
    let codex = BuiltInAgent::of("codex").unwrap();
    start_mac_agent_dir(codex, &dir, &home).unwrap();
    start_mac_agent_dir(codex, &dir, &home).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("config.toml")).unwrap(),
        "cli_auth_credentials_store = \"file\"\nmodel = \"o4\"\n"
    );
}

#[test]
fn starting_the_mac_codex_folder_replaces_planted_links() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, mine) = (tmp.path().join("home"), tmp.path().join("mine"));
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::write(home.join(".codex/config.toml"), "model = \"o4\"\n").unwrap();
    std::fs::write(&mine, "mine").unwrap();
    let codex = BuiltInAgent::of("codex").unwrap();
    let missing = tmp.path().join("missing");
    for (name, target) in [("a", &mine), ("b", &missing)] {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        worki_isolation::os::link(target, &dir.join("config.toml")).unwrap();
        start_mac_agent_dir(codex, &dir, &home).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("config.toml")).unwrap(),
            "cli_auth_credentials_store = \"file\"\nmodel = \"o4\"\n"
        );
    }
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
    assert!(!missing.exists());
}

#[test]
fn history_behind_a_planted_link_is_not_copied() {
    let root = tempfile::tempdir().unwrap();
    let at = |p: &str| root.path().join(p);
    let worktree = Path::new("/wt");
    std::fs::create_dir_all(at("mine").join(claude_project_key(worktree))).unwrap();
    std::fs::create_dir_all(at("from")).unwrap();
    worki_isolation::os::link(&at("mine"), &at("from/projects")).unwrap();
    start_claude_dir(&at("own"), Some(&at("from")), &[worktree]).unwrap();
    assert!(at("own").join(STARTED).is_file());
    assert!(!at("own/projects").exists());
}

#[test]
fn only_claude_code_signs_in_with_a_token_worki_creates() {
    assert_eq!(claude_sign_in_secret(), Some("CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(is_sign_in_secret("CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(!is_sign_in_secret("OPENAI_API_KEY"));
}

#[test]
fn a_planted_link_is_replaced_and_its_target_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let mine = root.path().join("mine");
    let secret = r#"{"oauthAccount":{"emailAddress":"me"},"token":"secret"}"#;
    let (repo, worktree) = (Path::new("/repo"), Path::new("/repo-wt"));
    for agent in BUILT_IN_AGENTS {
        let Some(trust) = &agent.trust else { continue };
        let dir = root.path().join(agent.executable);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&mine, secret).unwrap();
        let file = dir.join(trust.in_dir);
        worki_isolation::os::link(&mine, &file).unwrap();

        trust_in_agent_dir(agent.executable, &dir, repo, worktree).unwrap();

        assert_eq!(std::fs::read_to_string(&mine).unwrap(), secret);
        assert!(!file.is_symlink(), "{}", agent.executable);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("/repo-wt") && !text.contains("secret"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
}

#[test]
fn a_planted_link_is_no_identity() {
    let root = tempfile::tempdir().unwrap();
    let (login, mine) = (root.path().join("login"), root.path().join("mine"));
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(&mine, r#"{"userID":"me"}"#).unwrap();
    worki_isolation::os::link(&mine, &login.join(IDENTITY)).unwrap();
    assert_eq!(stored_identity(&login), None);

    let identity = Identity::from_iter([("userID".to_owned(), Value::from("u1"))]);
    store_identity(&login, &identity).unwrap();
    assert_eq!(stored_identity(&login), Some(identity));
    assert_eq!(
        std::fs::read_to_string(&mine).unwrap(),
        r#"{"userID":"me"}"#
    );
}

#[test]
fn starting_a_folder_writes_nothing_through_planted_links() {
    let root = tempfile::tempdir().unwrap();
    let at = |p: &str| root.path().join(p);
    let worktree = Path::new("/wt");
    let key = claude_project_key(worktree);
    for dir in ["from/projects", "linked", "entry/projects", "outside"] {
        std::fs::create_dir_all(at(dir)).unwrap();
    }
    std::fs::write(at("from/projects").join(&key), "planted").unwrap();
    let link = worki_isolation::os::link;
    link(&at("outside"), &at("linked/projects")).unwrap();
    link(&at("outside/marker"), &at("linked").join(STARTED)).unwrap();
    link(&at("outside/entry"), &at("entry/projects").join(&key)).unwrap();

    for own in ["linked", "entry"] {
        start_claude_dir(&at(own), Some(&at("from")), &[worktree]).unwrap();
        assert!(at(own).join(STARTED).is_file());
    }
    assert_eq!(std::fs::read_dir(at("outside")).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn an_update_keeps_the_files_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "model = \"o3\"\n").unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o600)).unwrap();
    trust_in_agent_dir("codex", dir.path(), Path::new("/r"), Path::new("/w")).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("o3") && text.contains("/w"));
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
}
