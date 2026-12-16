//! What worki asked of a chat agent that keeps running without worki (kept-alive remote chats),
//! so a fresh [`ChatProtocol`](super::ChatProtocol) can catch up with it after a restart.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::{Attachment, ChatSetting, PermissionAnswer};

/// Something worki asked of the chat's protocol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "call",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Call {
    Message {
        id: String,
        text: String,
        attachments: Vec<Attachment>,
    },
    Answer {
        request_id: String,
        answer: PermissionAnswer,
    },
    Interrupt,
    Background,
    StopTasks {
        task_ids: Vec<String>,
    },
    Set {
        setting: ChatSetting,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Entry<'a> {
    Start {
        transcript: Option<String>,
        #[serde(default)]
        start: Vec<String>,
    },
    Call {
        at: u64,
        call: Cow<'a, Call>,
    },
    Replied {
        at: u64,
    },
}

/// A journal's contents. Offsets count bytes of the agent's output.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Recorded {
    /// What the chat's conversation continued from when the agent started.
    pub transcript: Option<String>,
    /// The lines the protocol sent first.
    pub start: Vec<String>,
    /// Each call, with how much output worki had read when it made it.
    pub calls: Vec<(u64, Call)>,
    /// Where the output lines end that worki sent replies for.
    pub replied: HashSet<u64>,
}

pub(crate) struct Journal(File);

impl Journal {
    pub fn create(path: &Path, transcript: Option<&str>, start: &[String]) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut journal = Self(File::create(path).with_context(|| path.display().to_string())?);
        journal.write(&Entry::Start {
            transcript: transcript.map(str::to_owned),
            start: start.to_vec(),
        })?;
        Ok(journal)
    }

    pub fn open(path: &Path) -> Result<(Self, Recorded)> {
        let file = File::open(path).with_context(|| format!("no journal at {}", path.display()))?;
        let mut recorded = Recorded::default();
        for line in BufReader::new(file).lines().map_while(|l| l.ok()) {
            match serde_json::from_str(&line) {
                Ok(Entry::Start { transcript, start }) => {
                    recorded.transcript = transcript;
                    recorded.start = start;
                }
                Ok(Entry::Call { at, call }) => recorded.calls.push((at, call.into_owned())),
                Ok(Entry::Replied { at }) => {
                    recorded.replied.insert(at);
                }
                Err(_) => {}
            }
        }
        let file = OpenOptions::new().append(true).open(path)?;
        Ok((Self(file), recorded))
    }

    pub fn call(&mut self, at: u64, call: &Call) -> Result<()> {
        self.write(&Entry::Call {
            at,
            call: Cow::Borrowed(call),
        })
    }

    pub fn replied(&mut self, at: u64) -> Result<()> {
        self.write(&Entry::Replied { at })
    }

    fn write(&mut self, entry: &Entry<'_>) -> Result<()> {
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        self.0.write_all(&line)?;
        Ok(())
    }
}

/// Whether a protocol starts the same way it did, so replaying its calls matches the agent's
/// replies to the right requests. worki's own version may differ.
pub(crate) fn same_start(recorded: &[String], now: &[String]) -> bool {
    let normalize = |line: &String| match serde_json::from_str::<serde_json::Value>(line) {
        Ok(mut value) => {
            if let Some(info) = value.pointer_mut("/params/clientInfo") {
                info["version"] = serde_json::Value::Null;
            }
            value
        }
        Err(_) => serde_json::Value::String(line.clone()),
    };
    recorded.iter().map(normalize).eq(now.iter().map(normalize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chats").join("c.jsonl");
        let message = Call::Message {
            id: "m1".into(),
            text: "hi".into(),
            attachments: vec![Attachment::Text {
                name: "a.txt".into(),
                text: "a".into(),
            }],
        };
        let answer = Call::Answer {
            request_id: "r1".into(),
            answer: PermissionAnswer::Deny { message: None },
        };
        {
            let mut journal = Journal::create(&path, Some("before"), &["init".into()]).unwrap();
            journal.call(0, &message).unwrap();
            journal.replied(42).unwrap();
        }
        let (mut journal, _) = Journal::open(&path).unwrap();
        journal.call(42, &answer).unwrap();
        drop(journal);

        let (_, recorded) = Journal::open(&path).unwrap();
        assert_eq!(
            recorded,
            Recorded {
                transcript: Some("before".into()),
                start: vec!["init".into()],
                calls: vec![(0, message), (42, answer)],
                replied: HashSet::from([42]),
            }
        );
    }

    #[test]
    fn starts_the_same_whatever_worki_version() {
        let line = |version: &str, id: u32| {
            format!(
                r#"{{"id":{id},"method":"initialize","params":{{"clientInfo":{{"name":"worki","version":"{version}"}}}}}}"#
            )
        };
        assert!(same_start(&[line("0.9.0", 0)], &[line("0.10.0", 0)]));
        assert!(!same_start(&[line("0.9.0", 0)], &[line("0.9.0", 1)]));
        assert!(!same_start(&[line("0.9.0", 0)], &[]));
    }
}
