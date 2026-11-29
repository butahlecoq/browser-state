//! `OpenCode` session harness for live agent runs.
//!
//! One attempt owns one session. The session runs the pinned tool-free agent in
//! a dedicated workspace, so project instructions and browser tools cannot leak
//! into the decision. Every turn returns text plus the token usage reported by
//! `OpenCode`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;
use thiserror::Error;

/// Model used for the live series.
pub const DEFAULT_MODEL: &str = "opencode-go/deepseek-v4.1-flash";

/// Agent that pins the tool-free eval prompt.
pub const DEFAULT_AGENT: &str = "browser-state-eval";

/// Default per-turn timeout.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Default system prompt for a live evaluation session.
pub const DEFAULT_SYSTEM: &str = r#"You are a browser agent completing a shallow travel-search task.
You receive a task goal, the current observation, and the allowed action schema.
Reply with exactly one JSON object and no markdown.

The runner executes your decision. You never book, pay, log in, create an
account, enter personal data, or open a property detail page. If the observation
does not contain a needed fact, choose a read or action that can obtain it; if
the task cannot proceed, return give_up with a short reason. Never invent a
property, price, date, or filter state.

Decision forms:
{"decision":"act","role":"button","name":"Search","action":"click"}
{"decision":"act","role":"textbox","name":"Where to?","action":"fill","value":"Ginza, Tokyo"}
{"decision":"answer","properties":[{"name":"...","total_price":"..."}]}
{"decision":"give_up","reason":"..."}
"#;

/// Configuration for one live session.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SessionConfig {
    /// `opencode` binary.
    pub binary: PathBuf,
    /// Provider/model id.
    pub model: String,
    /// Agent id written into the workspace.
    pub agent: String,
    /// Dedicated workspace with no project instructions.
    pub workspace: PathBuf,
    /// System prompt for the agent.
    pub system: String,
    /// Per-turn timeout.
    pub timeout: Duration,
}

impl SessionConfig {
    /// Builds a config for a dedicated workspace.
    #[must_use]
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        Self {
            binary: PathBuf::from("opencode"),
            model: DEFAULT_MODEL.to_owned(),
            agent: DEFAULT_AGENT.to_owned(),
            workspace: workspace.into(),
            system: DEFAULT_SYSTEM.to_owned(),
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

/// Token usage reported by one or more model steps.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TokenUsage {
    /// Prompt tokens, including cached input.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Reasoning tokens, when reported separately.
    pub reasoning: u64,
    /// Input tokens served from cache.
    pub cache_read: u64,
}

impl TokenUsage {
    /// Total billable tokens. Cache reads are already part of input.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.reasoning)
    }

    fn merge(&mut self, other: Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
    }

    fn from_json(value: &Value) -> Self {
        Self {
            input: value.get("input").and_then(Value::as_u64).unwrap_or(0),
            output: value.get("output").and_then(Value::as_u64).unwrap_or(0),
            reasoning: value.get("reasoning").and_then(Value::as_u64).unwrap_or(0),
            cache_read: value
                .pointer("/cache/read")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }
    }
}

/// One turn's reply.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AgentReply {
    /// Concatenated text parts.
    pub text: String,
    /// Tokens spent in this turn.
    pub tokens: TokenUsage,
    /// Session id reported by `OpenCode`.
    pub session_id: Option<String>,
    /// Completed model steps.
    pub steps: usize,
    /// Wall time for the turn.
    pub elapsed_ms: u64,
}

/// A live session that keeps its history across turns.
#[derive(Debug)]
pub struct OpenCodeSession {
    config: SessionConfig,
    session_id: Option<String>,
    tokens: TokenUsage,
    turns: usize,
}

impl OpenCodeSession {
    /// Creates the workspace and agent file, then returns an unstarted session.
    pub fn new(config: SessionConfig) -> Result<Self, AgentError> {
        prepare_workspace(&config)?;
        Ok(Self {
            config,
            session_id: None,
            tokens: TokenUsage::default(),
            turns: 0,
        })
    }

    /// Session id after the first turn.
    #[must_use]
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// Cumulative token usage.
    #[must_use]
    pub const fn tokens(&self) -> TokenUsage {
        self.tokens
    }

    /// Turns completed.
    #[must_use]
    pub const fn turns(&self) -> usize {
        self.turns
    }

    /// Sends one turn and returns the parsed reply.
    pub fn ask(&mut self, prompt: &str) -> Result<AgentReply, AgentError> {
        if prompt.trim().is_empty() {
            return Err(AgentError::EmptyPrompt);
        }
        let args = self.args(prompt);
        let started = Instant::now();
        let output = run_with_timeout(
            &self.config.binary,
            &args,
            &self.config.workspace,
            self.config.timeout,
        )?;
        let parsed = parse_events(&output.stdout)?;
        if let Some(id) = parsed.session_id.clone() {
            self.session_id = Some(id.clone());
        }
        self.tokens.merge(parsed.tokens);
        self.turns = self.turns.saturating_add(1);
        Ok(AgentReply {
            text: parsed.text,
            tokens: parsed.tokens,
            session_id: self.session_id.clone(),
            steps: parsed.steps,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    fn args(&self, prompt: &str) -> Vec<String> {
        let mut args = vec![
            "run".to_owned(),
            "--standalone".to_owned(),
            "--format".to_owned(),
            "json".to_owned(),
            "--model".to_owned(),
            self.config.model.clone(),
            "--agent".to_owned(),
            self.config.agent.clone(),
        ];
        if let Some(id) = &self.session_id {
            args.push("--session".to_owned());
            args.push(id.clone());
        }
        args.push(prompt.to_owned());
        args
    }
}

#[derive(Default)]
struct ParsedTurn {
    text: String,
    tokens: TokenUsage,
    session_id: Option<String>,
    steps: usize,
}

struct CommandOutput {
    stdout: String,
}

fn parse_events(stdout: &str) -> Result<ParsedTurn, AgentError> {
    let mut parsed = ParsedTurn::default();
    let mut saw_json = false;
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|_| AgentError::Protocol {
            detail: format!("non-JSON output: {line}"),
        })?;
        saw_json = true;
        if let Some(id) = value.get("sessionID").and_then(Value::as_str) {
            parsed.session_id = Some(id.to_owned());
        }
        match value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "text" => {
                if let Some(text) = value.pointer("/part/text").and_then(Value::as_str) {
                    parsed.text.push_str(text);
                }
            }
            "step_finish" => {
                parsed.steps = parsed.steps.saturating_add(1);
                if let Some(tokens) = value.pointer("/part/tokens") {
                    parsed.tokens.merge(TokenUsage::from_json(tokens));
                }
            }
            "error" => {
                let detail = value
                    .get("error")
                    .map_or_else(|| line.to_owned(), ToString::to_string);
                return Err(AgentError::Protocol { detail });
            }
            _ => {}
        }
    }
    if !saw_json {
        return Err(AgentError::Protocol {
            detail: "opencode produced no JSON events".to_owned(),
        });
    }
    if parsed.text.trim().is_empty() {
        return Err(AgentError::EmptyReply);
    }
    Ok(parsed)
}

fn prepare_workspace(config: &SessionConfig) -> Result<(), AgentError> {
    let agent = config.agent.as_str();
    if agent.is_empty() || agent.contains('/') || agent.contains('\\') || agent.contains("..") {
        return Err(AgentError::InvalidAgent(config.agent.clone()));
    }
    let directory = config.workspace.join(".opencode").join("agents");
    std::fs::create_dir_all(&directory).map_err(|source| AgentError::Workspace {
        path: directory.clone(),
        source,
    })?;
    let path = directory.join(format!("{agent}.md"));
    let body = format!(
        "---\ndescription: browser-state live evaluation agent\nmode: primary\nmodel: {}\nsteps: 1\npermissions:\n  - action: \"*\"\n    resource: \"*\"\n    effect: deny\n---\n\n{}\n",
        config.model,
        config.system.trim()
    );
    std::fs::write(&path, body).map_err(|source| AgentError::AgentFile { path, source })
}

fn run_with_timeout(
    binary: &Path,
    args: &[String],
    directory: &Path,
    timeout: Duration,
) -> Result<CommandOutput, AgentError> {
    let mut child = Command::new(binary)
        .args(args)
        .current_dir(directory)
        .env("PWD", directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| AgentError::Spawn {
            binary: binary.to_path_buf(),
            source,
        })?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|source| AgentError::Wait {
            binary: binary.to_path_buf(),
            source,
        })? {
            let output = child
                .wait_with_output()
                .map_err(|source| AgentError::Wait {
                    binary: binary.to_path_buf(),
                    source,
                })?;
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if !status.success() {
                return Err(AgentError::Exit {
                    status: status.code(),
                    stdout,
                    stderr,
                });
            }
            return Ok(CommandOutput { stdout });
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let output = child.wait_with_output();
            let stderr = output
                .map(|output| String::from_utf8_lossy(&output.stderr).trim().to_owned())
                .unwrap_or_default();
            return Err(AgentError::Timeout {
                seconds: timeout.as_secs(),
                stderr,
            });
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The session could not produce a usable reply.
#[derive(Debug, Error)]
pub enum AgentError {
    /// The harness workspace could not be created.
    #[error("could not create harness workspace {path}: {source}")]
    Workspace {
        /// Directory path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
    /// The agent definition could not be written.
    #[error("could not write agent file {path}: {source}")]
    AgentFile {
        /// File path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
    /// The agent id is not a plain name.
    #[error("invalid agent id {0}")]
    InvalidAgent(String),
    /// The CLI could not be started.
    #[error("could not start {binary}: {source}")]
    Spawn {
        /// Binary path.
        binary: PathBuf,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
    /// Waiting for the CLI failed.
    #[error("could not wait for {binary}: {source}")]
    Wait {
        /// Binary path.
        binary: PathBuf,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
    /// The turn exceeded its timeout.
    #[error("opencode timed out after {seconds}s: {stderr}")]
    Timeout {
        /// Timeout in seconds.
        seconds: u64,
        /// Captured stderr.
        stderr: String,
    },
    /// The CLI exited unsuccessfully.
    #[error("opencode exited with {status:?}; stdout: {stdout}; stderr: {stderr}")]
    Exit {
        /// Exit code.
        status: Option<i32>,
        /// Captured stdout.
        stdout: String,
        /// Captured stderr.
        stderr: String,
    },
    /// The event stream did not match the expected protocol.
    #[error("opencode protocol error: {detail}")]
    Protocol {
        /// Detail.
        detail: String,
    },
    /// The model produced no text.
    #[error("opencode returned an empty reply")]
    EmptyReply,
    /// The caller sent an empty prompt.
    #[error("prompt is empty")]
    EmptyPrompt,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn workspace(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "browser-state-agent-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn parses_text_and_token_events() {
        let stdout = concat!(
            r#"{"type":"step_start","timestamp":1,"sessionID":"ses_1","part":{"type":"step-start"}}"#,
            "\n",
            r#"{"type":"text","timestamp":2,"sessionID":"ses_1","part":{"type":"text","text":"ok"}}"#,
            "\n",
            r#"{"type":"step_finish","timestamp":3,"sessionID":"ses_1","part":{"type":"step-finish","tokens":{"input":10,"output":2,"reasoning":1,"cache":{"read":4,"write":0}}}}"#,
            "\n"
        );
        let parsed = parse_events(stdout).expect("parsed");
        assert_eq!(parsed.text, "ok");
        assert_eq!(parsed.session_id.as_deref(), Some("ses_1"));
        assert_eq!(parsed.steps, 1);
        assert_eq!(parsed.tokens.input, 10);
        assert_eq!(parsed.tokens.output, 2);
        assert_eq!(parsed.tokens.reasoning, 1);
        assert_eq!(parsed.tokens.cache_read, 4);
        assert_eq!(parsed.tokens.total(), 13);
    }

    #[test]
    fn rejects_an_error_event() {
        let stdout = r#"{"type":"error","sessionID":"ses_1","error":{"message":"no model"}}"#;
        assert!(matches!(
            parse_events(stdout),
            Err(AgentError::Protocol { .. })
        ));
    }

    #[test]
    fn writes_a_tool_free_agent_pinned_to_the_model() {
        let directory = workspace("config");
        let mut config = SessionConfig::new(&directory);
        config.model = "provider/model".to_owned();
        config.system = "Reply with JSON.".to_owned();
        prepare_workspace(&config).expect("workspace");
        let path = directory.join(".opencode/agents/browser-state-eval.md");
        let body = std::fs::read_to_string(&path).expect("agent file");
        assert!(body.contains("model: provider/model"));
        assert!(body.contains("effect: deny"));
        assert!(body.contains("Reply with JSON."));
        std::fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn reuses_the_session_id_after_the_first_turn() {
        let directory = workspace("args");
        let config = SessionConfig::new(&directory);
        let mut session = OpenCodeSession::new(config).expect("session");
        assert!(!session.args("first").iter().any(|arg| arg == "--session"));
        session.session_id = Some("ses_1".to_owned());
        let args = session.args("second");
        let position = args
            .iter()
            .position(|arg| arg == "--session")
            .expect("flag");
        assert_eq!(args[position + 1], "ses_1");
        assert_eq!(args.last().map(String::as_str), Some("second"));
        std::fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    #[ignore = "requires opencode and an authenticated provider"]
    fn live_session_replies_and_reports_tokens() {
        let directory = workspace("live");
        let mut config = SessionConfig::new(&directory);
        config.system = "Reply with exactly: ok. Do not use tools.".to_owned();
        let mut session = OpenCodeSession::new(config).expect("session");
        let reply = session
            .ask("Reply with exactly: ok")
            .expect("live session reply");
        assert!(reply.text.to_lowercase().contains("ok"));
        assert_ne!(reply.tokens.total(), 0);
        assert_eq!(session.turns(), 1);
        std::fs::remove_dir_all(directory).expect("cleanup");
    }
}
