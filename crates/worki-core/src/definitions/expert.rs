//! An expert: one skill with its own agent settings, kept as `<id>/SKILL.md` (ADR 0024).

use serde::{de::IgnoredAny, Deserialize, Serialize};

use super::Kind;
use crate::{Error, Result};

const VERSION: u32 = 1;

/// What the SKILL.md says; [`Expert`] adds where it was found.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExpertSpec {
    pub name: String,
    pub description: String,
    /// An agent profile id.
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub instructions: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frontmatter {
    #[serde(default)]
    version: Option<u32>,
    name: String,
    description: String,
    agent: String,
    model: String,
    effort: String,
    /// Older files have it. Accepted so they still load; it does nothing.
    #[serde(default, rename = "permission", skip_serializing)]
    _permission: Option<IgnoredAny>,
}

fn parse(text: &str) -> Result<ExpertSpec> {
    let invalid = |m: String| Error::Definition(format!("SKILL.md: {m}"));
    let rest = text
        .trim_start_matches('\u{feff}')
        .strip_prefix("---")
        .ok_or_else(|| invalid("start it with a --- line and the frontmatter".into()))?;
    let (front, body) = rest
        .split_once("\n---")
        .ok_or_else(|| invalid("end the frontmatter with a --- line".into()))?;
    let meta: Frontmatter = serde_norway::from_str(front).map_err(|e| invalid(e.to_string()))?;
    if meta.version.is_some_and(|v| v > VERSION) {
        return Err(invalid("it needs a newer worki".into()));
    }
    let body = body.split_once('\n').map_or("", |(_, b)| b);
    let spec = ExpertSpec {
        name: meta.name,
        description: meta.description,
        agent: meta.agent,
        model: meta.model,
        effort: meta.effort,
        instructions: body.trim().to_owned(),
    };
    validate(&spec)?;
    Ok(spec)
}

fn render(spec: &ExpertSpec) -> Result<String> {
    let meta = Frontmatter {
        version: Some(VERSION),
        name: spec.name.trim().into(),
        description: spec.description.trim().into(),
        agent: spec.agent.clone(),
        model: spec.model.trim().into(),
        effort: spec.effort.trim().into(),
        _permission: None,
    };
    let front = serde_norway::to_string(&meta).map_err(|e| Error::Definition(e.to_string()))?;
    Ok(format!("---\n{front}---\n\n{}\n", spec.instructions.trim()))
}

pub fn validate(spec: &ExpertSpec) -> Result<()> {
    let missing = [
        ("a name", &spec.name),
        ("a description", &spec.description),
        ("an agent", &spec.agent),
        ("a model", &spec.model),
        ("an effort", &spec.effort),
        ("instructions", &spec.instructions),
    ]
    .into_iter()
    .find(|(_, v)| v.trim().is_empty());
    match missing {
        Some((what, _)) => Err(Error::Definition(format!("give the expert {what}"))),
        None => Ok(()),
    }
}

impl Kind for ExpertSpec {
    const FOLDER: &'static str = "experts";
    const NOUN: &'static str = "expert";
    const EXTENSION: &'static str = "";
    const INNER: Option<&'static str> = Some("SKILL.md");
    fn name(&self) -> &str {
        &self.name
    }
    fn parse(text: &str) -> Result<Self> {
        parse(text)
    }
    fn render(&self) -> Result<String> {
        render(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> ExpertSpec {
        ExpertSpec {
            name: "Reviewer".into(),
            description: "Reviews the branch: fails with a list".into(),
            agent: "claude".into(),
            model: "opus".into(),
            effort: "high".into(),
            instructions: "# Reviewer\n\nRead the diff.".into(),
        }
    }

    #[test]
    fn a_skill_file_round_trips() {
        let text = render(&spec()).unwrap();
        assert!(
            text.starts_with("---\nversion: 1\nname: Reviewer\n"),
            "{text}"
        );
        assert_eq!(parse(&text).unwrap(), spec());
    }

    #[test]
    fn a_file_without_a_version_is_read() {
        let text =
            "---\nname: a\ndescription: b\nagent: codex\nmodel: m\neffort: low\n---\nDo it.\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.instructions, "Do it.");
    }

    #[test]
    fn an_older_file_with_a_permission_is_read_and_loses_it() {
        let text = render(&spec())
            .unwrap()
            .replace("effort: high\n", "effort: high\npermission: read only\n");
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed, spec());
        assert!(!render(&parsed).unwrap().contains("permission"));
    }

    #[test]
    fn missing_settings_are_refused() {
        let text = "---\nname: a\ndescription: b\nagent: codex\n---\nDo it.\n";
        assert!(parse(text).is_err());
        let blank = ExpertSpec {
            model: " ".into(),
            ..spec()
        };
        assert!(validate(&blank)
            .unwrap_err()
            .to_string()
            .contains("a model"));
        assert!(parse("no frontmatter").is_err());
    }

    #[test]
    fn a_newer_format_is_refused() {
        let text = render(&spec()).unwrap().replace("version: 1", "version: 9");
        assert!(parse(&text)
            .unwrap_err()
            .to_string()
            .contains("newer worki"));
    }
}
