use super::*;

#[test]
fn delegation_lets_in_only_the_chosen_projects() {
    let chosen: DelegationAccess =
        serde_json::from_str(r#"{"kind":"projects","projects":["a"]}"#).unwrap();
    assert!(chosen.lets_in("a"));
    assert!(!chosen.lets_in("b"));
    assert!(DelegationAccess::All.lets_in("b"));
    assert!(!DelegationAccess::default().lets_in("a"));
}

#[test]
fn replaces_the_old_codex_installer_only() {
    let saved = |install: &str| AgentSettings {
        profiles: vec![AgentProfile {
            id: "x".into(),
            name: "Codex".into(),
            command: "codex".into(),
            install: Some(install.into()),
        }],
        ..AgentSettings::default()
    };
    for old in OLD_CODEX_INSTALLERS {
        let old = saved(old).with_known_installers();
        assert_eq!(old.profiles[0].install.as_deref(), known_installer("codex"));
    }
    let own = saved("brew install codex").with_known_installers();
    assert_eq!(
        own.profiles[0].install.as_deref(),
        Some("brew install codex")
    );
}

#[test]
fn projects_on_the_mac_keep_its_login_until_they_pick_an_account() {
    let mut settings = AgentSettings {
        default_accounts: [(CLAUDE.to_owned(), "claude".to_owned())].into(),
        ..Default::default()
    };
    assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Session);
    settings
        .project_sign_in
        .insert("p".into(), AccountSignIn::Folder);
    assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Session);
    settings
        .project_sign_in
        .insert("p".into(), AccountSignIn::Token);
    assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Token);
    settings.default_accounts.clear();
    assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Session);
}

#[test]
fn moves_claude_accounts_from_where_older_versions_kept_them() {
    let old: AgentSettings = serde_json::from_str(
        r#"{"profiles":[],"defaultProfile":null,
            "accounts":[{"id":"a","email":"a@x.com","plan":"max"},{"id":"b"}],
            "projectAccounts":{"p1":"b"},"defaultAccount":"a"}"#,
    )
    .unwrap();
    let s = old.with_accounts_moved();
    assert!(s.accounts.iter().all(|a| a.agent == CLAUDE));
    assert_eq!(s.account_of(CLAUDE, "p1").map(String::as_str), Some("b"));
    assert_eq!(s.account_of(CLAUDE, "p2").map(String::as_str), Some("a"));
    assert_eq!(s.account_of("codex", "p1"), None);
    let saved = serde_json::to_value(&s).unwrap();
    assert!(saved.get("projectAccounts").is_none() && saved.get("defaultAccount").is_none());
    let again: AgentSettings = serde_json::from_value(saved).unwrap();
    assert_eq!(again.with_accounts_moved(), s);
}

#[test]
fn projects_can_pick_no_account_over_the_default() {
    let mut s = AgentSettings {
        default_accounts: [("codex".to_owned(), "c1".to_owned())].into(),
        ..Default::default()
    };
    assert_eq!(s.account_of("codex", "p").map(String::as_str), Some("c1"));
    s.account_choices
        .entry("codex".into())
        .or_default()
        .insert("p".into(), None);
    assert_eq!(s.account_of("codex", "p"), None);
}

#[test]
fn adds_missing_built_in_agents_next_to_the_others() {
    let saved: AgentSettings = serde_json::from_str(
        r#"{"profiles":[{"id":"codex","name":"Codex","command":"codex --yolo"},{"id":"gemini","name":"Gemini CLI","command":"gemini"},{"id":"a","name":"Aider","command":"aider"}],"defaultProfile":"a"}"#,
    )
    .unwrap();
    let agents: Vec<_> = saved
        .with_built_in_agents()
        .profiles
        .into_iter()
        .map(|p| (p.id, p.command))
        .collect();
    assert_eq!(
        agents,
        [
            ("claude".into(), "claude".into()),
            ("codex".into(), "codex --yolo".into()),
            ("agy".into(), "agy".into()),
            ("grok".into(), "grok".into()),
            ("opencode".into(), "opencode".into()),
            ("a".into(), "aider".into())
        ]
    );
}

#[test]
fn backfills_installers_for_known_agents() {
    let old: AgentSettings = serde_json::from_str(
        r#"{"profiles":[{"id":"c","name":"C","command":"claude --model opus"},{"id":"x","name":"X","command":"aider"}],"defaultProfile":"c"}"#,
    )
    .unwrap();
    let s = old.with_known_installers();
    assert!(s.profiles[0]
        .install
        .as_deref()
        .unwrap()
        .contains("claude.ai/install.sh"));
    assert_eq!(s.profiles[1].install, None);
    assert_eq!(s.profiles[0].executable(), Some("claude"));
}

#[test]
fn isolation_secrets_go_global_but_sign_in_tokens_stay() {
    let settings: AgentSettings = serde_json::from_str(
        r#"{"profiles":[],"defaultProfile":null,"secrets":{
            "docker":["GH_TOKEN","CLAUDE_CODE_OAUTH_TOKEN"],
            "dockerSandbox":["GH_TOKEN","NPM_TOKEN"],
            "global":["A"],
            "project:p1":["B"]}}"#,
    )
    .unwrap();
    assert_eq!(
        settings.secrets_to_globalize("dockerSandbox"),
        [
            ("dockerSandbox".into(), "GH_TOKEN".into()),
            ("dockerSandbox".into(), "NPM_TOKEN".into()),
            ("docker".into(), "GH_TOKEN".into()),
        ] as [(String, String); 3]
    );
}

#[test]
fn reads_old_global_secret_list() {
    let old: AgentSettings =
        serde_json::from_str(r#"{"profiles":[],"defaultProfile":null,"secrets":["GH_TOKEN"]}"#)
            .unwrap();
    assert_eq!(old.secret_names(LEGACY_SCOPE), ["GH_TOKEN"]);
    let new: AgentSettings =
        serde_json::from_str(r#"{"profiles":[],"defaultProfile":null,"secrets":{"none":["A"]}}"#)
            .unwrap();
    assert_eq!(new.secret_names("none"), ["A"]);
    assert!(new.secret_names("macUser:_worki").is_empty());
}
