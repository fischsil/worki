use super::*;

#[test]
fn recognises_github_attachments() {
    let id = "0c8be692-1bd1-4c23-bde2-803bb31bc74e";
    let url = format!("https://github.com/user-attachments/assets/{id}");
    assert_eq!(attachment_id(&url), Some(id));
    assert_eq!(
        attachment_id("https://github.com/acme/web/assets/123abc"),
        Some("123abc")
    );
    assert_eq!(
        attachment_id("https://example.com/user-attachments/assets/1"),
        None
    );
    assert_eq!(
        attachment_id("https://github.com/user-attachments/assets/../x"),
        None
    );
}

#[test]
fn finds_the_signed_link_in_rendered_markdown() {
    let html = r#"<a href="https://private-user-images.githubusercontent.com/1/2-a.png?jwt=x"><img width="643" alt="image" src="https://private-user-images.githubusercontent.com/1/2-a.png?jwt=abc&amp;s=1" style="max-width: 100%"></a>"#;
    assert_eq!(
        signed_image_src(html).as_deref(),
        Some("https://private-user-images.githubusercontent.com/1/2-a.png?jwt=abc&s=1")
    );
    assert_eq!(signed_image_src("<p>no image</p>"), None);
}

#[test]
fn only_takes_images() {
    assert!(image_data_uri(b"\x89PNG\r\n\x1a\n...")
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert!(image_data_uri(&[0xff, 0xd8, 0xff, 0xe0])
        .unwrap()
        .starts_with("data:image/jpeg;"));
    assert_eq!(image_data_uri(b"<!DOCTYPE html>"), None);
}

#[test]
fn finds_the_failed_checks_and_their_jobs() {
    let json = r#"[
        {"name":"build","bucket":"fail","link":"https://github.com/o/r/actions/runs/43248948980/job/131289225457","description":""},
        {"name":"lint","bucket":"pass","link":"https://github.com/o/r/actions/runs/1/job/2","description":""},
        {"name":"deploy","bucket":"fail","link":"https://ci.example.com/build/7","description":"Deploy preview failed"}
    ]"#;
    let failed = parse_failed_checks(json).unwrap();
    let names: Vec<_> = failed.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["build", "deploy"]);
    assert_eq!(job_id(&failed[0].link), Some("131289225457"));
    assert_eq!(job_id(&failed[1].link), None);
    assert_eq!(
        job_id("https://github.com/o/r/actions/runs/1/job/2?pr=5"),
        Some("2")
    );
}

#[test]
fn keeps_the_log_before_each_error_within_its_step() {
    let log = "\u{feff}2026-11-12T15:34:52.3305179Z ##[group]Run ./gradlew check\n\
2026-11-12T15:34:52.3305180Z shell: /usr/bin/bash -e {0}\n\
2026-11-12T15:34:52.3305181Z ##[endgroup]\n\
2026-11-12T15:42:00.1522651Z SearchTest > validFrom should be now() \u{1b}[31mFAILED\u{1b}[0m\n\
2026-11-12T15:43:05.7533069Z BUILD FAILED in 8m 13s\n\
2026-11-12T15:43:06.1517714Z ##[error]Process completed with exit code 1.\n\
2026-11-12T15:43:06.1542115Z ##[group]Run dorny/test-reporter\n\
2026-11-12T15:43:07.1476000Z 1 failed\n\
2026-11-12T15:43:07.1476001Z ##[error]Failed test were found\n\
2026-11-12T15:43:12.6172669Z Cleaning up orphan processes\n";
    assert_eq!(
        log_excerpt(log).as_deref(),
        Some(
            "shell: /usr/bin/bash -e {0}\nSearchTest > validFrom should be now() FAILED\n\
BUILD FAILED in 8m 13s\nProcess completed with exit code 1.\n…\nFailed test were found"
        )
    );
    assert_eq!(log_excerpt("2026-11-12T15:43:12.6172669Z all good\n"), None);
}

#[test]
fn reads_the_draft_from_a_fenced_answer() {
    let draft = parse_draft(
        "Here it is:\n```json\n{\"title\": \" Add refunds \", \"body\": \"## Summary\\n- webhooks {x}\"}\n```",
    )
    .unwrap();
    assert_eq!(draft.title, "Add refunds");
    assert_eq!(draft.body, "## Summary\n- webhooks {x}");
    assert_eq!(parse_draft("no json here"), None);
    assert_eq!(parse_draft(r#"{"title": " ", "body": "x"}"#), None);
}

#[test]
fn merges_authored_and_reviewing_prs() {
    let pr = |n: u64, author: &str, decision: &str| {
        format!(
            r#"{{"number":{n},"title":"T{n}","url":"u{n}","author":{{"login":"{author}"}},"headRefName":"b{n}","baseRefName":"main","reviewDecision":"{decision}"}}"#
        )
    };
    let mine = pr(7, "me", "");
    let theirs = pr(9, "ana", "REVIEW_REQUIRED");
    let authored = format!("[{mine}]");
    let requested = format!("[{theirs},{mine}]");
    let reviewed = format!("[{},{theirs}]", pr(8, "bo", "APPROVED"));
    let prs = merge_open_prs(&authored, &[&requested, &reviewed]).unwrap();
    let summary: Vec<_> = prs
        .iter()
        .map(|p| (p.number, p.branch.as_str(), p.authored, p.approved))
        .collect();
    assert_eq!(
        summary,
        [
            (9, "b9", false, false),
            (8, "b8", false, true),
            (7, "b7", true, false)
        ]
    );
    assert_eq!(prs[0].author, "ana");
}

#[test]
fn counts_checks_by_outcome() {
    let pr = parse_pr(
        r#"{"number":42,"title":"Fix login","url":"https://github.com/o/r/pull/42","state":"OPEN","isDraft":false,"baseRefName":"main",
           "statusCheckRollup":[
             {"status":"COMPLETED","conclusion":"SUCCESS"},
             {"status":"COMPLETED","conclusion":"FAILURE"},
             {"status":"IN_PROGRESS","conclusion":""},
             {"state":"SUCCESS"}]}"#,
    )
    .unwrap();
    assert_eq!(
        (
            pr.number,
            pr.base.as_str(),
            pr.checks_passed,
            pr.checks_failed,
            pr.checks_pending
        ),
        (42, "main", 2, 1, 1)
    );
}

#[test]
fn reads_unresolved_review_comments_from_all_pages() {
    let page = |threads: &str| {
        format!(
            r#"{{"data":{{"repository":{{"pullRequest":{{"reviewThreads":{{"pageInfo":{{"hasNextPage":false,"endCursor":null}},"nodes":[{threads}]}}}}}}}}}}"#
        )
    };
    let json = format!(
        "[{},{}]",
        page(
            r#"{"isResolved":false,"path":"src/a.rs","line":3,"diffSide":"RIGHT","comments":{"nodes":[{"body":"rename","author":{"login":"ana"}},{"body":"agreed","author":{"login":"bo"}}]}},
               {"isResolved":true,"path":"src/a.rs","line":9,"diffSide":"RIGHT","comments":{"nodes":[{"body":"done","author":{"login":"ana"}}]}}"#
        ),
        page(
            r#"{"isResolved":false,"path":"src/b.rs","line":null,"diffSide":"LEFT","comments":{"nodes":[{"body":"why?","author":null}]}}"#
        ),
    );
    let comments = parse_comments(&json).unwrap();
    let bodies: Vec<_> = comments.iter().map(|c| c.body.as_str()).collect();
    assert_eq!(bodies, ["rename", "agreed", "why?"]);
    assert_eq!(comments[0].side, "new");
    assert_eq!(comments[1].author, "bo");
    assert_eq!(comments[2].line, None);
    assert_eq!(comments[2].side, "old");
    assert_eq!(comments[2].author, "");
}
