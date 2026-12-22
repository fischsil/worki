//! Experts and workflows: files the user owns, found by id over a list of sources (ADR 0024).
//! Today the only source is the personal folder; a repo source can be added to the list later.

pub mod expert;
pub mod workflow;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{Error, Result};
pub use expert::{ExpertSpec, Permission};
pub use workflow::{OnFailure, Step, WorkflowSpec};

pub const PERSONAL: &str = "personal";

/// An expert or a workflow as found in a source.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Definition<S> {
    pub id: String,
    #[serde(flatten)]
    pub spec: S,
    pub source: String,
    /// Of the file's text, so a run can record which copy it used.
    pub hash: String,
}

pub type Expert = Definition<ExpertSpec>;
pub type Workflow = Definition<WorkflowSpec>;

/// What the store needs to know of a kind of definition.
pub trait Kind: Sized {
    const FOLDER: &'static str;
    const NOUN: &'static str;
    /// Each definition is the entry `<id><EXTENSION>` in the kind's folder: the file itself, or a
    /// folder that holds the file `INNER`.
    const EXTENSION: &'static str;
    const INNER: Option<&'static str>;
    fn name(&self) -> &str;
    fn parse(text: &str) -> Result<Self>;
    fn render(&self) -> Result<String>;
}

struct Source {
    name: &'static str,
    dir: PathBuf,
}

pub struct Definitions {
    /// Searched in order; new files go to the first.
    sources: Vec<Source>,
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
    let name = match name.chars().any(|c| c.is_ascii_alphanumeric()) {
        true => name,
        false => fallback,
    };
    crate::jobs::unique_key(name, taken)
}

fn write(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().expect("a file in a folder");
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn entry<S: Kind>(dir: &Path, id: &str) -> PathBuf {
    dir.join(S::FOLDER).join(format!("{id}{}", S::EXTENSION))
}

fn path<S: Kind>(dir: &Path, id: &str) -> PathBuf {
    let entry = entry::<S>(dir, id);
    S::INNER.map_or_else(|| entry.clone(), |file| entry.join(file))
}

fn missing<S: Kind>(id: &str) -> Error {
    Error::Definition(format!("there is no {} \"{id}\"", S::NOUN))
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

    fn ids<S: Kind>(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for source in &self.sources {
            let Ok(entries) = std::fs::read_dir(source.dir.join(S::FOLDER)) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(id) = name.strip_suffix(S::EXTENSION).map(str::to_owned) else {
                    continue;
                };
                if check_id(&id).is_ok()
                    && path::<S>(&source.dir, &id).is_file()
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
        }
        ids.sort();
        ids
    }

    /// The first source that has `id`, and the file's text there.
    fn find<S: Kind>(&self, id: &str) -> Result<(&Source, String)> {
        check_id(id)?;
        self.sources
            .iter()
            .find_map(|s| Some((s, std::fs::read_to_string(path::<S>(&s.dir, id)).ok()?)))
            .ok_or_else(|| missing::<S>(id))
    }

    /// The file as it is on disk, for editing.
    pub fn text<S: Kind>(&self, id: &str) -> Result<String> {
        Ok(self.find::<S>(id)?.1)
    }

    pub fn get<S: Kind>(&self, id: &str) -> Result<Definition<S>> {
        let (source, text) = self.find::<S>(id)?;
        S::parse(&text)
            .map(|spec| definition(id, spec, source, &text))
            .map_err(|e| Error::Definition(format!("{} {id}: {e}", S::NOUN)))
    }

    /// Every definition that can be read; a broken file is left out and logged.
    pub fn list<S: Kind>(&self) -> Vec<Definition<S>> {
        self.ids::<S>()
            .iter()
            .filter_map(|id| self.get(id).inspect_err(|e| tracing::warn!("{e}")).ok())
            .collect()
    }

    /// Creates a definition when `id` is `None`, else rewrites it. The id is kept.
    pub fn save<S: Kind>(&self, id: Option<&str>, spec: &S) -> Result<Definition<S>> {
        self.save_text(id, &spec.render()?)
    }

    pub fn save_text<S: Kind>(&self, id: Option<&str>, text: &str) -> Result<Definition<S>> {
        let spec = S::parse(text)?;
        let own = &self.sources[0];
        let id = match id {
            Some(id) => {
                check_id(id)?;
                if !path::<S>(&own.dir, id).is_file() {
                    return Err(missing::<S>(id));
                }
                id.to_owned()
            }
            None => new_id(spec.name(), S::NOUN, &self.ids::<S>()),
        };
        write(&path::<S>(&own.dir, &id), text)?;
        Ok(definition(&id, spec, own, text))
    }

    /// Only the personal copy is deleted.
    pub fn delete<S: Kind>(&self, id: &str) -> Result<()> {
        check_id(id)?;
        let entry = entry::<S>(&self.sources[0].dir, id);
        match S::INNER {
            Some(_) if entry.is_dir() => std::fs::remove_dir_all(entry)?,
            None if entry.is_file() => std::fs::remove_file(entry)?,
            _ => {}
        }
        Ok(())
    }
}

fn definition<S>(id: &str, spec: S, source: &Source, text: &str) -> Definition<S> {
    Definition {
        id: id.into(),
        spec,
        source: source.name.into(),
        hash: crate::secrets::fingerprint(text),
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
        let a = defs.save(None, &spec("Code Reviewer")).unwrap();
        let b = defs.save(None, &spec("Code Reviewer")).unwrap();
        assert_eq!(
            (a.id.as_str(), b.id.as_str()),
            ("code-reviewer", "code-reviewer-2")
        );
        let renamed = defs.save(Some("code-reviewer"), &spec("Strict")).unwrap();
        assert_eq!(renamed.id, "code-reviewer");
        assert_eq!(renamed.spec.name, "Strict");
        assert_ne!(renamed.hash, a.hash);
        assert!(dir.path().join("experts/code-reviewer/SKILL.md").is_file());
        assert_eq!(defs.list::<ExpertSpec>().len(), 2);
        defs.delete::<ExpertSpec>("code-reviewer-2").unwrap();
        assert_eq!(defs.list::<ExpertSpec>().len(), 1);
    }

    #[test]
    fn workflows_are_files_named_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let defs = Definitions::personal(dir.path().into());
        let w = defs.save(None, &flow("Ship it!")).unwrap();
        assert_eq!(w.id, "ship-it");
        assert!(dir.path().join("workflows/ship-it.yaml").is_file());
        defs.save(Some("ship-it"), &flow("Renamed")).unwrap();
        assert_eq!(
            defs.get::<WorkflowSpec>("ship-it").unwrap().spec.name,
            "Renamed"
        );
        assert_eq!(defs.list::<WorkflowSpec>().len(), 1);
        defs.delete::<WorkflowSpec>("ship-it").unwrap();
        assert!(defs.get::<WorkflowSpec>("ship-it").is_err());
    }

    #[test]
    fn broken_files_and_bad_ids_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let defs = Definitions::personal(dir.path().into());
        std::fs::create_dir_all(dir.path().join("workflows")).unwrap();
        std::fs::write(dir.path().join("workflows/bad.yaml"), "name: [").unwrap();
        assert!(defs.list::<WorkflowSpec>().is_empty());
        assert!(defs.get::<WorkflowSpec>("bad").is_err());
        assert!(defs.get::<ExpertSpec>("../x").is_err());
        assert!(defs.save(Some("a/b"), &flow("n")).is_err());
        assert!(defs.save(Some("missing"), &spec("n")).is_err());
    }
}
