#[test]
fn reads_the_commits_from_a_fenced_answer() {
    let files = ["a.rs", "b.rs", "c.rs"].map(String::from);
    let commits = super::parse_commits(
        "```json\n[{\"message\": \" Fix a \", \"files\": [\"a.rs\", \"x.rs\"]}, {\"message\": \"Add b\\n\\nWhy.\", \"files\": [\"b.rs\", \"a.rs\"]}, {\"message\": \"Empty\", \"files\": []}]\n```",
        &files,
    )
    .unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(
        (commits[0].message.as_str(), commits[0].files.clone()),
        ("Fix a", vec!["a.rs".to_string()])
    );
    assert_eq!(commits[1].message, "Add b\n\nWhy.");
    assert_eq!(commits[1].files, ["b.rs", "c.rs"]);
    assert_eq!(super::parse_commits("no json", &files), None);
    assert_eq!(super::parse_commits("[]", &files), None);
}

#[test]
fn parses_name_status_with_renames() {
    let files = parse_name_status("M\0src/a.rs\0R087\0old.rs\0new name.rs\0D\0gone.txt\0");
    let got: Vec<_> = files
        .iter()
        .map(|f| (f.code.as_str(), f.path.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("M ", "src/a.rs"),
            ("R ", "new name.rs"),
            ("D ", "gone.txt")
        ]
    );
}

use super::*;

#[test]
fn reads_what_branches_were_started_from() {
    let bases = parse_branch_bases(
        "branch.feat/login.workibase origin/develop\nbranch.fix.v1.2.workibase main\n",
    );
    assert_eq!(bases["feat/login"], "origin/develop");
    assert_eq!(bases["fix.v1.2"], "main");
    assert_eq!(bases.len(), 2);
}

#[test]
fn parses_worktree_list() {
    let text = "worktree /r/app\nHEAD abc\nbranch refs/heads/main\n\n\
                worktree /w/feat\nHEAD def\nbranch refs/heads/feat/x\nlocked\n\n\
                worktree /w/detached\nHEAD 123\ndetached\nprunable gitdir file points to non-existent location\n\n";
    let wts = parse_worktree_porcelain(text);
    assert_eq!(wts.len(), 3);
    assert!(wts[0].is_main);
    assert_eq!(wts[1].branch.as_deref(), Some("feat/x"));
    assert!(wts[1].locked && !wts[1].is_main);
    assert_eq!(wts[2].branch, None);
    assert!(wts[2].prunable);
}

#[test]
fn skips_bare_entry() {
    let text = "worktree /r/app.git\nbare\n\nworktree /w/a\nHEAD a\nbranch refs/heads/a\n";
    let wts = parse_worktree_porcelain(text);
    assert_eq!(wts.len(), 1);
    assert_eq!(wts[0].path, PathBuf::from("/w/a"));
}

#[test]
fn leaves_out_the_sandbox_placeholder_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, content: &str, readonly: bool| {
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(readonly);
        std::fs::set_permissions(&path, permissions).unwrap();
    };
    file(".bashrc", "", true);
    file("empty.txt", "", false);
    file("readonly.txt", "text", true);
    let changed = |path: &str, code: &str| super::ChangedFile {
        path: path.into(),
        code: code.into(),
        ..Default::default()
    };
    let mut files = vec![
        changed(".bashrc", "??"),
        changed("empty.txt", "??"),
        changed("readonly.txt", "??"),
        changed("src/main.rs", " M"),
    ];
    super::drop_sandbox_placeholders(&super::Host::Local, dir.path(), &mut files);
    let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["empty.txt", "readonly.txt", "src/main.rs"]);
}

#[test]
fn parses_status_v2() {
    let text =
        "# branch.oid abc\0# branch.head feat\0# branch.upstream origin/feat\0# branch.ab +2 -1\0\
                1 .M N... 100644 100644 100644 a a src/main.rs\0\
                2 R. N... 100644 100644 100644 a a R100 new name.rs\0old.rs\0\
                u UU N... 100644 100644 100644 100644 a b c both.rs\0\
                ? notes.txt\0";
    let s = parse_status_v2(text);
    let files: Vec<_> = s
        .changed_files
        .iter()
        .map(|f| (f.code.as_str(), f.path.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            (" M", "src/main.rs"),
            ("R ", "new name.rs"),
            ("UU", "both.rs"),
            ("??", "notes.txt")
        ]
    );
    assert_eq!(s.conflicts, ["both.rs"]);
}

#[test]
fn parses_numstat_with_renames_and_binaries() {
    let counts = super::parse_numstat(concat!(
        "3\t1\tsrc/a.rs\0",
        "-\t-\tlogo.png\0",
        "2\t0\t\0old.rs\0new.rs\0",
    ));
    let lines = |added, removed| Some(super::LineCounts { added, removed });
    assert_eq!(counts["src/a.rs"], lines(3, 1));
    assert_eq!(counts["logo.png"], None);
    assert_eq!(counts["new.rs"], lines(2, 0));
    assert!(!counts.contains_key("old.rs"));
}
