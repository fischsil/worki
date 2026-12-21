use crate::*;

/// An agent worki knows and offers from the start. In containers worki keeps its folder
/// (settings, history, memory) on the host, the project's or a worktree's own, and its login in
/// an account's login folder, which environments on the account share.
pub struct BuiltInAgent {
    pub executable: &'static str,
    pub title: &'static str,
    /// Installs it where it isn't yet.
    pub installer: &'static str,
    /// The flag that runs it without permission prompts.
    pub skip_permissions: &'static str,
    /// The agent's folder, from the home folder.
    pub dir: &'static str,
    /// Tells environments the agent's folder, and what they were made with.
    pub dir_env: DirEnv,
    /// The login file's name in the login folder.
    pub file: &'static str,
    /// Tells environments the login folder, and what they were made with.
    pub env: &'static str,
    /// Whether the agent keeps its login in its folder, where worki links it to the file in the
    /// login folder, rather than being told the login folder.
    pub links_login: bool,
    /// Signs in in a terminal, leaving the login file where the agent keeps it in the home
    /// folder; `None` for agents worki keeps no accounts for.
    pub sign_in: Option<&'static str>,
    /// How it's made to keep its login in the login file rather than in the system's keyring,
    /// which on the Mac is the user's own.
    pub file_login: Option<FileLogin>,
    /// Whose account the sign-in asks for, when it isn't the agent's maker's.
    pub provider: Option<&'static str>,
    /// Where who the login is can be read.
    pub login_email: LoginEmail,
    /// The variable it takes a sign-in token from, which worki can create for it
    /// (`claude setup-token`).
    pub token_secret: Option<&'static str>,
    /// Where the agent records that it trusts a folder, so worki can answer its question;
    /// `None` for agents that don't ask.
    pub trust: Option<Trust>,
}

pub enum FileLogin {
    /// A line at the top of the config file in the agent's own folder.
    Config(&'static str),
    /// A variable that, set, does it.
    Env(&'static str),
}

impl BuiltInAgent {
    /// The variable, set to this, that keeps its login in the login file, for agents told so
    /// with one.
    pub fn file_login_env(&self) -> Option<(&'static str, &'static str)> {
        match self.file_login {
            Some(FileLogin::Env(var)) => Some((var, "1")),
            _ => None,
        }
    }
}

/// The variable an agent's folder is given in.
pub enum DirEnv {
    /// One the agent reads.
    Agent(&'static str),
    /// One only worki reads, linking the agent's folder in the home folder to it.
    Linked(&'static str),
}

impl DirEnv {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Agent(name) | Self::Linked(name) => name,
        }
    }
}

/// Where who an agent's login signs in as is.
pub enum LoginEmail {
    /// Asked of the agent (`claude auth status`).
    Asked,
    /// In the ID token of the login file.
    IdToken,
    /// In a field of the login file.
    Field(&'static str),
    /// In a field of the first entry of the login file, an object of logins by scope.
    EntryField(&'static str),
    /// Nowhere.
    Unknown,
}

pub struct Trust {
    /// Config file, relative to the home directory.
    pub file: &'static str,
    /// The same file in the agent's folder when it's given one elsewhere ([`DirEnv`]).
    pub in_dir: &'static str,
    pub format: TrustFormat,
}

/// How a config file records the folders the agent trusts.
pub enum TrustFormat {
    ClaudeJson,
    CodexToml,
    AntigravityJson,
    GrokToml,
}

impl BuiltInAgent {
    pub fn of(executable: &str) -> Option<&'static BuiltInAgent> {
        BUILT_IN_AGENTS.iter().find(|l| l.executable == executable)
    }

    /// Where the agent keeps its login file from the home folder.
    pub fn link(&self) -> String {
        format!("{}/{}", self.dir, self.file)
    }
}

/// Where Claude Code keeps its login when told (`CLAUDE_SECURESTORAGE_CONFIG_DIR`).
pub const CLAUDE_LOGIN_ENV: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";
pub(crate) const CLAUDE_CONFIG_ENV: &str = "CLAUDE_CONFIG_DIR";

/// Claude Code first: environments record what they were made with in this order
/// (`Container::made_with`).
pub const BUILT_IN_AGENTS: &[BuiltInAgent] = &[
    BuiltInAgent {
        executable: "claude",
        title: "Claude Code",
        installer: CLAUDE_INSTALLER,
        skip_permissions: "--dangerously-skip-permissions",
        dir: ".claude",
        dir_env: DirEnv::Agent(CLAUDE_CONFIG_ENV),
        file: ".credentials.json",
        env: CLAUDE_LOGIN_ENV,
        links_login: false,
        sign_in: Some("claude auth login --claudeai"),
        file_login: None,
        provider: None,
        login_email: LoginEmail::Asked,
        token_secret: Some("CLAUDE_CODE_OAUTH_TOKEN"),
        trust: Some(Trust {
            file: ".claude.json",
            in_dir: ".claude.json",
            format: TrustFormat::ClaudeJson,
        }),
    },
    BuiltInAgent {
        executable: "codex",
        title: "Codex",
        installer: "curl -fsSL https://chatgpt.com/codex/install.sh | env -u CODEX_HOME CODEX_NON_INTERACTIVE=1 sh",
        skip_permissions: "--dangerously-bypass-approvals-and-sandbox",
        dir: ".codex",
        dir_env: DirEnv::Agent("CODEX_HOME"),
        file: "auth.json",
        env: "WORKI_CODEX_LOGIN",
        links_login: true,
        sign_in: Some("codex login --device-auth -c cli_auth_credentials_store=file"),
        file_login: Some(FileLogin::Config("cli_auth_credentials_store = \"file\"")),
        provider: Some("ChatGPT"),
        login_email: LoginEmail::IdToken,
        token_secret: None,
        trust: Some(Trust {
            file: ".codex/config.toml",
            in_dir: "config.toml",
            format: TrustFormat::CodexToml,
        }),
    },
    BuiltInAgent {
        executable: "agy",
        title: "Antigravity",
        installer: include_str!("agy-install.sh"),
        skip_permissions: "--dangerously-skip-permissions",
        dir: ".gemini/antigravity-cli",
        dir_env: DirEnv::Linked("WORKI_AGY_DIR"),
        file: "antigravity-oauth-token",
        env: "WORKI_AGY_LOGIN",
        links_login: true,
        sign_in: Some("agy acp --login"),
        file_login: Some(FileLogin::Env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")),
        provider: Some("Google"),
        login_email: LoginEmail::Field("id_token_email"),
        token_secret: None,
        trust: Some(Trust {
            file: ".gemini/antigravity-cli/settings.json",
            in_dir: "settings.json",
            format: TrustFormat::AntigravityJson,
        }),
    },
    BuiltInAgent {
        executable: "grok",
        title: "Grok",
        installer: "curl -fsSL https://x.ai/cli/install.sh | bash",
        skip_permissions: "--always-approve",
        dir: ".grok",
        dir_env: DirEnv::Agent("GROK_HOME"),
        file: "auth.json",
        env: "WORKI_GROK_LOGIN",
        links_login: true,
        sign_in: Some("grok login --device-auth"),
        file_login: None,
        provider: Some("xAI"),
        login_email: LoginEmail::EntryField("email"),
        token_secret: None,
        trust: Some(Trust {
            file: ".grok/trusted_folders.toml",
            in_dir: "trusted_folders.toml",
            format: TrustFormat::GrokToml,
        }),
    },
    BuiltInAgent {
        executable: "opencode",
        title: "OpenCode",
        installer: "curl -fsSL https://opencode.ai/install | bash -s -- --no-modify-path && mkdir -p \"$HOME/.local/bin\" && ln -sf \"$HOME/.opencode/bin/opencode\" \"$HOME/.local/bin/opencode\"",
        skip_permissions: "--dangerously-skip-permissions",
        dir: ".local/share/opencode",
        dir_env: DirEnv::Linked("WORKI_OPENCODE_DIR"),
        file: "auth.json",
        env: "WORKI_OPENCODE_LOGIN",
        links_login: false,
        sign_in: None,
        file_login: None,
        provider: None,
        login_email: LoginEmail::Unknown,
        token_secret: None,
        trust: None,
    },
];

/// Links the folder of `executable`, an agent that can't be told its folder, to the one the
/// environment has for it, replacing a folder of the environment's own; `None` for other agents.
pub fn link_agent_dir_script(executable: &str) -> Option<String> {
    let login = BuiltInAgent::of(executable)?;
    let DirEnv::Linked(env) = login.dir_env else {
        return None;
    };
    let dir = login.dir;
    let parent = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    Some(format!(
        "if [ -n \"${{{env}:-}}\" ]; then if [ -d \"$HOME/{dir}\" ] && [ ! -L \"$HOME/{dir}\" ]; then rm -rf \"$HOME/{dir}\"; fi; mkdir -p \"$HOME/{parent}\" && ln -sfn \"${env}\" \"$HOME/{dir}\"; fi"
    ))
}
