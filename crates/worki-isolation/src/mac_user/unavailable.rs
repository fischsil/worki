//! User Isolation on an OS that has none: every use fails, and the doctor says why.

use std::path::PathBuf;

use anyhow::{bail, Result};

use crate::{Backend, Check, Isolation, Launch, LaunchRequest, Workspace};

pub const DEFAULT_AGENT_USER: &str = "_worki";
pub const AGENT_GROUP: &str = "_worki_agents";

const UNAVAILABLE: &str = "User Isolation is only available on macOS and Linux.";

pub struct MacUser {
    user: String,
}

impl MacUser {
    pub fn new(user: String) -> Self {
        Self { user }
    }
}

impl Backend for MacUser {
    fn isolation(&self) -> Isolation {
        Isolation::MacUser {
            user: self.user.clone(),
        }
    }

    fn launch(&self, _req: &LaunchRequest) -> Result<Launch> {
        bail!(UNAVAILABLE)
    }

    fn grant_access(&self, _ws: &Workspace) -> Result<()> {
        bail!(UNAVAILABLE)
    }

    fn doctor(&self, _ws: Option<&Workspace>) -> Vec<Check> {
        vec![
            Check::new("available", false, "", "User Isolation isn't available")
                .detail(UNAVAILABLE),
        ]
    }

    fn which(&self, _command: &str) -> Option<String> {
        None
    }

    fn home(&self) -> Option<PathBuf> {
        None
    }
}
