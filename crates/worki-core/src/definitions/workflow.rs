//! A workflow: steps that run one after another in one worktree, some of them side by side, kept as `<id>.yaml` (ADR 0024).

use serde::{Deserialize, Serialize};

use super::Kind;
use crate::{Error, Result};

const VERSION: u32 = 1;

/// What happens when a step fails.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum OnFailure {
    #[default]
    Stop,
    Continue,
    /// Runs from `step` (1-based, an earlier one) again, at most `max` times.
    BackTo {
        step: usize,
        max: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Step {
    Expert {
        expert: String,
        #[serde(default)]
        input: String,
        #[serde(default)]
        on_failure: OnFailure,
    },
    Prompt {
        prompt: String,
        /// An agent profile id.
        agent: String,
        model: String,
        effort: String,
        #[serde(default)]
        on_failure: OnFailure,
    },
    WaitForMe,
    /// Expert and prompt steps that run at the same time in the worktree; at most one edits files.
    Parallel {
        steps: Vec<Step>,
        #[serde(default)]
        on_failure: OnFailure,
    },
}

impl Step {
    pub fn on_failure(&self) -> OnFailure {
        match self {
            Self::Expert { on_failure, .. }
            | Self::Prompt { on_failure, .. }
            | Self::Parallel { on_failure, .. } => on_failure.clone(),
            Self::WaitForMe => OnFailure::Stop,
        }
    }

    /// The steps that run: the branches of a parallel step, else the step itself.
    pub fn branches(&self) -> &[Step] {
        match self {
            Self::Parallel { steps, .. } => steps,
            other => std::slice::from_ref(other),
        }
    }

    /// What the step does, in a few words.
    pub fn label(&self) -> String {
        match self {
            Self::Expert { expert, .. } => expert.clone(),
            Self::Prompt { agent, .. } => format!("a prompt for {agent}"),
            Self::WaitForMe => "wait for the user's OK".into(),
            Self::Parallel { steps, .. } => {
                let labels: Vec<String> = steps.iter().map(Self::label).collect();
                format!("{} in parallel", labels.join(" and "))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSpec {
    pub name: String,
    pub steps: Vec<Step>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWorkflow {
    #[serde(default)]
    version: Option<u32>,
    name: String,
    steps: Vec<RawStep>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expert: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wait_for: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parallel: Option<Vec<RawStep>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_failure: Option<RawOnFailure>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum RawOnFailure {
    /// `continue` or `stop`.
    Word(String),
    BackTo {
        back_to_step: usize,
        #[serde(default = "one")]
        max: u32,
    },
}

fn one() -> u32 {
    1
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Definition(message.into())
}

pub fn parse(text: &str) -> Result<WorkflowSpec> {
    let raw: RawWorkflow = serde_norway::from_str(text).map_err(|e| invalid(e.to_string()))?;
    if raw.version.is_some_and(|v| v > VERSION) {
        return Err(invalid("this workflow needs a newer worki"));
    }
    let steps = raw
        .steps
        .into_iter()
        .enumerate()
        .map(|(i, s)| step_from(s).map_err(|e| invalid(format!("step {}: {e}", i + 1))))
        .collect::<Result<_>>()?;
    let spec = WorkflowSpec {
        name: raw.name,
        steps,
    };
    validate(&spec)?;
    Ok(spec)
}

fn step_from(raw: RawStep) -> std::result::Result<Step, String> {
    let on_failure = match raw.on_failure {
        None => OnFailure::Stop,
        Some(RawOnFailure::Word(w)) if w == "stop" => OnFailure::Stop,
        Some(RawOnFailure::Word(w)) if w == "continue" => OnFailure::Continue,
        Some(RawOnFailure::Word(w)) => return Err(format!("on_failure can't be \"{w}\"")),
        Some(RawOnFailure::BackTo { back_to_step, max }) => OnFailure::BackTo {
            step: back_to_step,
            max,
        },
    };
    let text = |v: Option<String>, what: &str| v.ok_or_else(|| format!("give it {what}"));
    if let Some(branches) = raw.parallel {
        if raw.expert.is_some() || raw.prompt.is_some() || raw.wait_for.is_some() {
            return Err("a parallel step only lists its steps".into());
        }
        let steps = branches
            .into_iter()
            .enumerate()
            .map(|(i, b)| match step_from(b) {
                Ok(Step::WaitForMe | Step::Parallel { .. }) => Err(format!(
                    "parallel step {}: use an expert or a prompt",
                    i + 1
                )),
                other => other.map_err(|e| format!("parallel step {}: {e}", i + 1)),
            })
            .collect::<std::result::Result<_, _>>()?;
        return Ok(Step::Parallel { steps, on_failure });
    }
    match (raw.expert, raw.prompt, raw.wait_for) {
        (Some(expert), None, None) if raw.agent.is_none() => Ok(Step::Expert {
            expert,
            input: raw.input.unwrap_or_default(),
            on_failure,
        }),
        (None, Some(prompt), None) if raw.input.is_none() => Ok(Step::Prompt {
            prompt,
            agent: text(raw.agent, "an agent")?,
            model: text(raw.model, "a model")?,
            effort: text(raw.effort, "an effort")?,
            on_failure,
        }),
        (None, None, Some(w)) if w == "me" && on_failure == OnFailure::Stop => Ok(Step::WaitForMe),
        _ => Err("use one of expert, prompt or wait_for: me".into()),
    }
}

pub fn render(spec: &WorkflowSpec) -> Result<String> {
    let steps = spec.steps.iter().map(raw_step).collect();
    let raw = RawWorkflow {
        version: Some(VERSION),
        name: spec.name.trim().into(),
        steps,
    };
    serde_norway::to_string(&raw).map_err(|e| invalid(e.to_string()))
}

fn raw_step(step: &Step) -> RawStep {
    let on_failure = match step.on_failure() {
        OnFailure::Stop => None,
        OnFailure::Continue => Some(RawOnFailure::Word("continue".into())),
        OnFailure::BackTo { step, max } => Some(RawOnFailure::BackTo {
            back_to_step: step,
            max,
        }),
    };
    let some = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
    match step {
        Step::Expert { expert, input, .. } => RawStep {
            expert: Some(expert.clone()),
            input: some(input),
            on_failure,
            ..RawStep::default()
        },
        Step::Prompt {
            prompt,
            agent,
            model,
            effort,
            ..
        } => RawStep {
            prompt: Some(prompt.trim().into()),
            agent: Some(agent.clone()),
            model: Some(model.trim().into()),
            effort: Some(effort.trim().into()),
            on_failure,
            ..RawStep::default()
        },
        Step::WaitForMe => RawStep {
            wait_for: Some("me".into()),
            ..RawStep::default()
        },
        Step::Parallel { steps, .. } => RawStep {
            parallel: Some(steps.iter().map(raw_step).collect()),
            on_failure,
            ..RawStep::default()
        },
    }
}

/// The checks that need nothing outside the workflow.
pub fn validate(spec: &WorkflowSpec) -> Result<()> {
    if spec.name.trim().is_empty() {
        return Err(invalid("give the workflow a name"));
    }
    if spec.steps.is_empty() {
        return Err(invalid("add at least one step"));
    }
    for (i, step) in spec.steps.iter().enumerate() {
        let number = i + 1;
        let fail = |m: &str| Err(invalid(format!("step {number}: {m}")));
        if let Step::Parallel { steps, .. } = step {
            if steps.len() < 2 {
                return fail("run at least two steps in parallel");
            }
            if steps.iter().any(|s| s.on_failure() != OnFailure::Stop) {
                return fail("set what happens on failure for the parallel step as a whole");
            }
        }
        if let Some(problem) = step.branches().iter().find_map(missing) {
            return fail(problem);
        }
        if let OnFailure::BackTo { step, max } = step.on_failure() {
            if step == 0 || step >= number {
                return fail("on failure, go back to an earlier step");
            }
            if max == 0 {
                return fail("go back at least once");
            }
        }
    }
    Ok(())
}

fn missing(step: &Step) -> Option<&'static str> {
    match step {
        Step::Expert { expert, .. } if expert.trim().is_empty() => Some("pick an expert"),
        Step::Prompt { prompt, .. } if prompt.trim().is_empty() => Some("write the prompt"),
        Step::Prompt {
            agent,
            model,
            effort,
            ..
        } if [agent, model, effort].iter().any(|v| v.trim().is_empty()) => {
            Some("pick the agent, model and effort")
        }
        _ => None,
    }
}

/// The ids of the experts and agent profiles the workflow names, for checking they exist.
pub fn references(spec: &WorkflowSpec) -> (Vec<&str>, Vec<&str>) {
    let mut experts = Vec::new();
    let mut agents = Vec::new();
    for step in spec.steps.iter().flat_map(Step::branches) {
        match step {
            Step::Expert { expert, .. } => experts.push(expert.as_str()),
            Step::Prompt { agent, .. } => agents.push(agent.as_str()),
            Step::WaitForMe | Step::Parallel { .. } => {}
        }
    }
    (experts, agents)
}

impl Kind for WorkflowSpec {
    const FOLDER: &'static str = "workflows";
    const NOUN: &'static str = "workflow";
    const EXTENSION: &'static str = ".yaml";
    const INNER: Option<&'static str> = None;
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

    const SHIP: &str = "\
version: 1
name: Ship ticket
steps:
- expert: planner
  input: Take the oldest ticket.
- prompt: Implement plan.md.
  agent: codex
  model: gpt-5
  effort: medium
- expert: reviewer
  on_failure:
    back_to_step: 2
    max: 3
- wait_for: me
- expert: merger
  on_failure: continue
";

    #[test]
    fn a_workflow_round_trips() {
        let spec = parse(SHIP).unwrap();
        assert_eq!(spec.steps.len(), 5);
        assert_eq!(
            spec.steps[2].on_failure(),
            OnFailure::BackTo { step: 2, max: 3 }
        );
        assert_eq!(spec.steps[3], Step::WaitForMe);
        assert_eq!(render(&spec).unwrap(), SHIP);
        let (experts, agents) = references(&spec);
        assert_eq!(experts, ["planner", "reviewer", "merger"]);
        assert_eq!(agents, ["codex"]);
    }

    #[test]
    fn a_prompt_step_keeps_continue_from_the_ui_to_the_file() {
        let spec: WorkflowSpec = serde_json::from_value(serde_json::json!({
            "name": "n",
            "steps": [{"kind": "prompt", "prompt": "p", "agent": "claude", "model": "m", "effort": "low",
                       "onFailure": {"kind": "continue"}}],
        }))
        .unwrap();
        let text = render(&spec).unwrap();
        assert!(text.contains("on_failure: continue"), "{text}");
        assert_eq!(parse(&text).unwrap(), spec);
    }

    #[test]
    fn steps_run_in_parallel() {
        let text = "\
version: 1
name: n
steps:
- parallel:
  - expert: reviewer
  - expert: test-writer
    input: Cover the change.
  on_failure: continue
";
        let spec = parse(text).unwrap();
        assert_eq!(spec.steps[0].branches().len(), 2);
        assert_eq!(spec.steps[0].on_failure(), OnFailure::Continue);
        assert_eq!(render(&spec).unwrap(), text);
        assert_eq!(references(&spec).0, ["reviewer", "test-writer"]);
        for bad in [
            "- parallel:\n  - expert: a",
            "- parallel:\n  - expert: a\n  - wait_for: me",
            "- parallel:\n  - expert: a\n  - expert: b\n    on_failure: continue",
            "- parallel:\n  - expert: a\n  - parallel:\n    - expert: b\n    - expert: c",
        ] {
            assert!(
                parse(&format!("name: n\nsteps:\n{bad}\n")).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_file_without_a_version_is_read() {
        let spec = parse("name: n\nsteps:\n- expert: a\n").unwrap();
        assert_eq!(spec.steps[0].on_failure(), OnFailure::Stop);
    }

    #[test]
    fn going_back_must_point_to_an_earlier_step() {
        for bad in [
            "back_to_step: 1",
            "back_to_step: 0",
            "back_to_step: 1\n    max: 0",
        ] {
            let text = format!("name: n\nsteps:\n- expert: a\n  on_failure:\n    {bad}\n");
            assert!(parse(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn steps_must_be_one_kind() {
        for bad in [
            "- expert: a\n  prompt: b",
            "- prompt: p\n  agent: a",
            "- wait_for: you",
            "- wait_for: me\n  on_failure: continue",
            "- expert: a\n  on_failure: retry",
            "- expert: a\n  unknown: 1",
        ] {
            assert!(
                parse(&format!("name: n\nsteps:\n{bad}\n")).is_err(),
                "{bad}"
            );
        }
        assert!(parse("name: n\nsteps: []\n").is_err());
        assert!(parse("version: 2\nname: n\nsteps:\n- expert: a\n").is_err());
    }
}
