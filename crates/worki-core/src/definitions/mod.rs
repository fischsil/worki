//! Experts and workflows: files the user owns, found by id over a list of sources (ADR 0024).
//! Today the only source is the personal folder; a repo source can be added to the list later.

pub mod expert;
pub mod workflow;

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{Error, Result};
pub use expert::{Expert, ExpertSpec, Permission};
pub use workflow::{OnFailure, Step, Workflow, WorkflowSpec};

const EXPERTS: &str = "experts";
const WORKFLOWS: &str = "workflows";
pub const PERSONAL: &str = "personal";

struct Source {
    name: &'static str,
    dir: PathBuf,
}

pub struct Definitions {
    /// Searched in order; new files go to the first.
    sources: Vec<Source>,
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// An id names a file or folder, so it must stay inside its folder.
fn check_id(id: &str) -> Result<()> {
    let bad = id.is_empty() || id.starts_with('.') || id.contains(['/', '\\']);
    if bad {
        return Err(Error::Definition(format!("\"{id}\" is not an id")));
    }
    Ok(())
}

/// The name as a slug, numbered when it is taken. It never changes after.
fn new_id(name: &str, fallback: &str, taken: &[String]) -> String {
    let base = if name.chars().any(|c| c.is_ascii_alphanumeric()) {
        crate::paths::slug(name)
    } else {
        fallback.to_owned()
    };
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| !taken.contains(id))
        .expect("an unused number")
}

fn write(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().expect("a file in a folder");
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

impl Definitions {
    /// Experts in `<dir>/experts`, workflows in `<dir>/workflows`.
    pub fn personal(dir: PathBuf) -> Self {
        Self {
            sources: vec![Source {
                name: PERSONAL,
                dir,
            }],
        }
    }

    fn own(&self) -> &Source {
        &self.sources[0]
    }

    fn expert_file(dir: &Path, id: &str) -> PathBuf {
        dir.join(EXPERTS).join(id).join(expert::FILE)
    }

    fn workflow_file(dir: &Path, id: &str) -> PathBuf {
        dir.join(WORKFLOWS)
            .join(format!("{id}.{}", workflow::EXTENSION))
    }

    fn ids(&self, kind: &str) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for source in &self.sources {
            let Ok(entries) = std::fs::read_dir(source.dir.join(kind)) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let id = if kind == EXPERTS {
                    entry.path().join(expert::FILE).is_file().then_some(name)
                } else {
                    name.strip_suffix(&format!(".{}", workflow::EXTENSION))
                        .map(str::to_owned)
                };
                if let Some(id) = id.filter(|id| check_id(id).is_ok() && !ids.contains(id)) {
                    ids.push(id);
                }
            }
        }
        ids.sort();
        ids
    }

    fn read_expert(source: &Source, id: &str) -> Option<Result<Expert>> {
        let text = std::fs::read_to_string(Self::expert_file(&source.dir, id)).ok()?;
        Some(expert::parse(&text).map(|spec| Expert {
            id: id.into(),
            spec,
            source: source.name.into(),
            hash: hash(&text),
        }))
    }

    fn read_workflow(source: &Source, id: &str) -> Option<Result<Workflow>> {
        let text = std::fs::read_to_string(Self::workflow_file(&source.dir, id)).ok()?;
        Some(workflow::parse(&text).map(|spec| Workflow {
            id: id.into(),
            spec,
            source: source.name.into(),
            hash: hash(&text),
        }))
    }

    pub fn expert(&self, id: &str) -> Result<Expert> {
        check_id(id)?;
        self.sources
            .iter()
            .find_map(|s| Self::read_expert(s, id))
            .unwrap_or_else(|| Err(Error::Definition(format!("there is no expert \"{id}\""))))
            .map_err(|e| Error::Definition(format!("expert {id}: {e}")))
    }

    pub fn workflow(&self, id: &str) -> Result<Workflow> {
        check_id(id)?;
        self.sources
            .iter()
            .find_map(|s| Self::read_workflow(s, id))
            .unwrap_or_else(|| Err(Error::Definition(format!("there is no workflow \"{id}\""))))
            .map_err(|e| Error::Definition(format!("workflow {id}: {e}")))
    }

    /// Every expert that can be read; a broken file is left out and logged.
    pub fn experts(&self) -> Vec<Expert> {
        self.ids(EXPERTS)
            .iter()
            .filter_map(|id| self.expert(id).inspect_err(|e| tracing::warn!("{e}")).ok())
            .collect()
    }

    pub fn workflows(&self) -> Vec<Workflow> {
        self.ids(WORKFLOWS)
            .iter()
            .filter_map(|id| {
                self.workflow(id)
                    .inspect_err(|e| tracing::warn!("{e}"))
                    .ok()
            })
            .collect()
    }

    /// The SKILL.md as it is on disk, for editing.
    pub fn expert_text(&self, id: &str) -> Result<String> {
        check_id(id)?;
        self.sources
            .iter()
            .find_map(|s| std::fs::read_to_string(Self::expert_file(&s.dir, id)).ok())
            .ok_or_else(|| Error::Definition(format!("there is no expert \"{id}\"")))
    }

    /// Creates an expert when `id` is `None`, else rewrites it. The id is kept.
    pub fn save_expert(&self, id: Option<&str>, spec: &ExpertSpec) -> Result<Expert> {
        let text = expert::render(spec)?;
        self.save_expert_text(id, &text)
    }

    pub fn save_expert_text(&self, id: Option<&str>, text: &str) -> Result<Expert> {
        let spec = expert::parse(text)?;
        let id = match id {
            Some(id) => {
                self.expert(id)?;
                id.to_owned()
            }
            None => new_id(&spec.name, "expert", &self.ids(EXPERTS)),
        };
        write(&Self::expert_file(&self.own().dir, &id), text)?;
        self.expert(&id)
    }

    pub fn save_workflow(&self, id: Option<&str>, spec: &WorkflowSpec) -> Result<Workflow> {
        let text = workflow::render(spec)?;
        let id = match id {
            Some(id) => {
                check_id(id)?;
                id.to_owned()
            }
            None => new_id(&spec.name, "workflow", &self.ids(WORKFLOWS)),
        };
        write(&Self::workflow_file(&self.own().dir, &id), &text)?;
        self.workflow(&id)
    }

    /// Only the personal copy is deleted.
    pub fn delete_expert(&self, id: &str) -> Result<()> {
        check_id(id)?;
        let dir = self.own().dir.join(EXPERTS).join(id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn delete_workflow(&self, id: &str) -> Result<()> {
        check_id(id)?;
        let file = Self::workflow_file(&self.own().dir, id);
        if file.exists() {
            std::fs::remove_file(file)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str) -> ExpertSpec {
        ExpertSpec {
            name: name.into(),
            description: "d".into(),
            agent: "claude".into(),
            model: "m".into(),
            effort: "high".into(),
            permission: Permission::EditFiles,
            instructions: "Do it.".into(),
        }
    }

    fn flow(name: &str) -> WorkflowSpec {
        WorkflowSpec {
            name: name.into(),
            steps: vec![Step::WaitForMe],
        }
    }

    #[test]
    fn ids_come_from_the_first_name_and_stay() {
        let dir = tempfile::tempdir().unwrap();
        let defs = Definitions::personal(dir.path().into());
        let a = defs.save_expert(None, &spec("Code Reviewer")).unwrap();
        let b = defs.save_expert(None, &spec("Code Reviewer")).unwrap();
        assert_eq!(
            (a.id.as_str(), b.id.as_str()),
            ("code-reviewer", "code-reviewer-2")
        );
        let renamed = defs
            .save_expert(Some("code-reviewer"), &spec("Strict"))
            .unwrap();
        assert_eq!(renamed.id, "code-reviewer");
        assert_eq!(renamed.spec.name, "Strict");
        assert_ne!(renamed.hash, a.hash);
        assert!(dir.path().join("experts/code-reviewer/SKILL.md").is_file());
        assert_eq!(defs.experts().len(), 2);
        defs.delete_expert("code-reviewer-2").unwrap();
        assert_eq!(defs.experts().len(), 1);
    }

    #[test]
    fn workflows_are_files_named_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let defs = Definitions::personal(dir.path().into());
        let w = defs.save_workflow(None, &flow("Ship it!")).unwrap();
        assert_eq!(w.id, "ship-it");
        assert!(dir.path().join("workflows/ship-it.yaml").is_file());
        defs.save_workflow(Some("ship-it"), &flow("Renamed"))
            .unwrap();
        assert_eq!(defs.workflow("ship-it").unwrap().spec.name, "Renamed");
        assert_eq!(defs.workflows().len(), 1);
        defs.delete_workflow("ship-it").unwrap();
        assert!(defs.workflow("ship-it").is_err());
    }

    #[test]
    fn broken_files_and_bad_ids_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let defs = Definitions::personal(dir.path().into());
        std::fs::create_dir_all(dir.path().join("workflows")).unwrap();
        std::fs::write(dir.path().join("workflows/bad.yaml"), "name: [").unwrap();
        assert!(defs.workflows().is_empty());
        assert!(defs.workflow("bad").is_err());
        assert!(defs.expert("../x").is_err());
        assert!(defs.save_workflow(Some("a/b"), &flow("n")).is_err());
        assert!(defs.save_expert(Some("missing"), &spec("n")).is_err());
    }
}
