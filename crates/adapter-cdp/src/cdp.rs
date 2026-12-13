//! Blocking transport for the Chrome `DevTools` Protocol.
//!
//! This module deliberately contains no DOM, accessibility, or adapter-contract
//! types. It exposes a serialized command channel, buffered protocol events, and
//! a small launcher for a local headless Chromium. Callers are responsible for
//! target and document epochs, action validation, and deciding whether a lost
//! response permits a retry.
//!
//! Commands on one [`CdpClient`] are serialized: a call blocks until the matching
//! response arrives, buffering every protocol event seen on the way. A command
//! whose response never arrives therefore blocks indefinitely; a failed call
//! after send must be treated as an unknown side-effect outcome by the caller.

use std::collections::VecDeque;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

/// Largest WebSocket payload accepted from Chromium. A full AX tree for a very
/// large document can reach tens of megabytes; this ceiling keeps a single
/// message bounded while allowing legitimate page snapshots.
const MAX_WEBSOCKET_MESSAGE_BYTES: usize = 128 * 1024 * 1024;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// How long [`ChromiumProcess::launch`] waits for `DevToolsActivePort`.
const LAUNCH_DEADLINE: Duration = Duration::from_secs(30);
/// Pinned window size. The live protocol records this viewport, and pointer
/// actions can only hit-test inside it.
pub(crate) const VIEWPORT_WIDTH: u32 = 1440;
/// Pinned window height.
pub(crate) const VIEWPORT_HEIGHT: u32 = 900;
/// Poll interval while waiting for `DevToolsActivePort`.
const LAUNCH_POLL_INTERVAL: Duration = Duration::from_millis(25);
/// Timeout for the small HTTP request used by [`ChromiumProcess::page_targets`].
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);

/// Environment variable naming a persistent browser profile directory.
///
/// An unset or empty value keeps the temporary per-launch profile. A supplied
/// directory is created when missing and is not removed when the browser
/// exits, so a measurement can reuse consent or clearance state across
/// attempts. Reuse is a recorded reset limitation, not a fresh context.
pub const PROFILE_ENV: &str = "BROWSER_STATE_PROFILE";

/// Environment variable that launches a headed browser when truthy.
///
/// A headed launch needs a display. On Linux, setting this without
/// `DISPLAY` or `WAYLAND_DISPLAY` is a launch error rather than a silent
/// fallback to headless.
pub const HEADED_ENV: &str = "BROWSER_STATE_HEADED";

/// Environment variable that passes `--disable-extensions` when truthy.
///
/// A measurement profile may belong to a real browser that carries a relay
/// extension. Disabling extensions keeps that profile's cookies and clearance
/// without letting the extension act on the page.
pub const DISABLE_EXTENSIONS_ENV: &str = "BROWSER_STATE_DISABLE_EXTENSIONS";

/// Environment variable with an existing browser WebSocket endpoint.
///
/// When set, [`crate::CdpAdapter`] connects to that browser instead of
/// launching one. The endpoint's browser is not killed on drop.
pub const CDP_URL_ENV: &str = "BROWSER_STATE_CDP_URL";

/// Environment variable selecting a page target by URL substring.
///
/// Required when an attached browser has several tabs; a substring that
/// matches no page is an explicit error, not an empty success.
pub const TARGET_URL_ENV: &str = "BROWSER_STATE_TARGET_URL";

/// Errors produced by the CDP transport.
#[derive(Debug, thiserror::Error)]
pub enum CdpError {
    /// Chromium could not be spawned, exited early, or never exposed a port.
    #[error("failed to launch Chromium: {0}")]
    Launch(String),

    /// The dependency-free HTTP request for the target list failed.
    #[error("HTTP request failed for {url}: {reason}")]
    Http {
        /// Requested endpoint.
        url: String,
        /// Transport, status, or framing failure.
        reason: String,
    },

    /// The WebSocket transport failed below the CDP message layer.
    #[error("WebSocket transport failure: {0}")]
    WebSocket(String),

    /// Chromium returned a CDP error object for a command.
    #[error("CDP protocol error from {method}: {message}")]
    Protocol {
        /// Method that produced the error.
        method: String,
        /// Error message, including the CDP code when present.
        message: String,
    },

    /// The WebSocket closed, or the peer closed it while a response was pending.
    #[error("CDP connection is closed: {0}")]
    Disconnected(String),

    /// A bounded wait expired before the expected message arrived.
    #[error("timed out after {duration:?} while waiting for {operation}")]
    Timeout {
        /// Configured timeout.
        duration: Duration,
        /// What the caller was waiting for.
        operation: String,
    },

    /// A message did not match the CDP response or event envelope.
    #[error("invalid CDP response: {0}")]
    InvalidResponse(String),

    /// An I/O operation on the socket failed.
    #[error("I/O failure: {0}")]
    Io(#[from] io::Error),
}

/// A CDP event seen while waiting for a command response or through
/// [`CdpClient::next_event`].
#[derive(Debug, Clone, PartialEq)]
pub struct CdpEvent {
    /// CDP method name, for example `Page.loadEventFired`.
    pub method: String,
    /// Event payload. `null` when Chromium omitted `params`.
    pub params: Value,
    /// Flat-session id for events delivered to a session, otherwise `None`.
    pub session_id: Option<String>,
}

/// A blocking CDP client over one WebSocket connection.
///
/// The client sends one command at a time. Responses are matched by command id;
/// events encountered while waiting are retained and returned by
/// [`CdpClient::take_events`] or [`CdpClient::next_event`].
pub struct CdpClient {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    events: VecDeque<CdpEvent>,
}

impl fmt::Debug for CdpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CdpClient")
            .field("next_id", &self.next_id)
            .field("buffered_events", &self.events.len())
            .finish_non_exhaustive()
    }
}

impl CdpClient {
    /// Connects to a browser or page WebSocket URL and performs the handshake.
    pub fn connect(ws_url: &str) -> Result<Self, CdpError> {
        // `Accessibility.getFullAXTree` on a large document legitimately exceeds
        // tungstenite's 16 MiB default frame limit (a 35k-node page produced a
        // 19 MB tree). Raise both limits to a documented ceiling: above it the
        // message is still rejected, but a real AX payload is not mistaken for a
        // transport failure.
        let config = tungstenite::protocol::WebSocketConfig::default()
            .max_frame_size(Some(MAX_WEBSOCKET_MESSAGE_BYTES))
            .max_message_size(Some(MAX_WEBSOCKET_MESSAGE_BYTES));
        let (ws, _response) = tungstenite::client::connect_with_config(ws_url, Some(config), 3)
            .map_err(|error| websocket_error(ws_url, error))?;
        Ok(Self {
            ws,
            next_id: 1,
            events: VecDeque::new(),
        })
    }

    /// Sends a command on the browser connection and waits for its response.
    ///
    /// Events observed before the response are buffered, not discarded. The
    /// returned value is the CDP `result` object, or `null` if Chromium omitted
    /// it. A CDP `error` object becomes [`CdpError::Protocol`].
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, CdpError> {
        self.call_inner(None, method, params)
    }

    /// Sends a command in an attached flat session and waits for its response.
    ///
    /// `session_id` is included as the top-level `sessionId` field required by
    /// CDP flat-session routing.
    pub fn call_session(
        &mut self,
        session_id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, CdpError> {
        self.call_inner(Some(session_id), method, params)
    }

    /// Sends a command on the browser connection with a bounded response wait.
    ///
    /// A timeout leaves the side effect unconfirmed; the caller must not retry
    /// a mutating command. The connection remains usable because the read
    /// timeout is restored.
    pub fn call_with_timeout(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, CdpError> {
        self.call_inner_with_timeout(None, method, params, timeout)
    }

    /// Sends a command in an attached flat session with a bounded response wait.
    pub fn call_session_with_timeout(
        &mut self,
        session_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, CdpError> {
        self.call_inner_with_timeout(Some(session_id), method, params, timeout)
    }

    /// Returns every event buffered while waiting for previous responses.
    ///
    /// The buffer is drained. Events are never dropped silently by the transport;
    /// callers that do not drain them retain them until the client is dropped.
    pub fn take_events(&mut self) -> Vec<CdpEvent> {
        self.events.drain(..).collect()
    }

    /// Waits up to `timeout` for the next event.
    ///
    /// Already-buffered events are returned without touching the socket. A
    /// timeout is recoverable: the read timeout is restored and the connection
    /// remains usable. Requests must not be outstanding when this is called,
    /// because a response received here is reported as an invalid message.
    pub fn next_event(&mut self, timeout: Duration) -> Result<CdpEvent, CdpError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(event);
        }
        if timeout.is_zero() {
            return Err(CdpError::Timeout {
                duration: timeout,
                operation: "a CDP event".to_owned(),
            });
        }

        self.set_read_timeout(Some(timeout))?;
        let result = self.read_next_event(timeout);
        let restored = self.set_read_timeout(None);
        match (result, restored) {
            (Ok(event), Ok(())) => Ok(event),
            (Ok(_), Err(error)) | (Err(error), _) => Err(error),
        }
    }

    fn call_inner_with_timeout(
        &mut self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, CdpError> {
        self.set_read_timeout(Some(timeout))?;
        let result = self.call_inner(session_id, method, params);
        let restored = self.set_read_timeout(None);
        match (result, restored) {
            (Ok(value), Ok(())) => Ok(value),
            (Ok(_), Err(error)) | (Err(error), _) => Err(error),
        }
    }

    fn call_inner(
        &mut self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, CdpError> {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).ok_or_else(|| {
            CdpError::InvalidResponse("CDP command id space exhausted".to_owned())
        })?;
        let request = request_message(id, method, params, session_id);
        self.ws
            .send(Message::text(request))
            .map_err(|error| write_error(method, error))?;

        let operation = format!("response to {method}");
        loop {
            let text = self.read_text(&operation, None)?;
            let mut value: Value = serde_json::from_str(&text).map_err(|error| {
                CdpError::InvalidResponse(format!(
                    "non-JSON WebSocket message while waiting for {method}: {error}"
                ))
            })?;

            if let Some(event) = event_from_value(&value)? {
                self.events.push_back(event);
                continue;
            }

            let response_id = value.get("id").and_then(Value::as_u64).ok_or_else(|| {
                CdpError::InvalidResponse(format!(
                    "message while waiting for {method} has neither a method nor a numeric id: {value}"
                ))
            })?;
            if response_id != id {
                return Err(CdpError::InvalidResponse(format!(
                    "expected response id {id} for {method}, got {response_id}"
                )));
            }
            if let Some(error) = value.get("error") {
                return Err(CdpError::Protocol {
                    method: method.to_owned(),
                    message: protocol_error_message(error),
                });
            }
            // The validated envelope is disposable; DOM and AX results can be tens of MiB.
            return Ok(value.get_mut("result").map_or(Value::Null, Value::take));
        }
    }

    fn read_next_event(&mut self, timeout: Duration) -> Result<CdpEvent, CdpError> {
        let text = self.read_text("a CDP event", Some(timeout))?;
        let value: Value = serde_json::from_str(&text).map_err(|error| {
            CdpError::InvalidResponse(format!(
                "non-JSON WebSocket message while waiting for event: {error}"
            ))
        })?;
        event_from_value(&value)?.ok_or_else(|| {
            CdpError::InvalidResponse(format!(
                "received a command response while waiting for an event: {value}"
            ))
        })
    }

    fn read_text(
        &mut self,
        operation: &str,
        timeout: Option<Duration>,
    ) -> Result<String, CdpError> {
        loop {
            match self.ws.read() {
                Ok(Message::Text(text)) => return Ok(text.as_str().to_owned()),
                Ok(Message::Binary(bytes)) => {
                    return Err(CdpError::InvalidResponse(format!(
                        "unexpected binary WebSocket message of {} bytes while waiting for {operation}",
                        bytes.len()
                    )));
                }
                Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {}
                Ok(Message::Close(frame)) => {
                    let reason = frame.map_or_else(
                        || "no close reason".to_owned(),
                        |frame| format!("{} ({})", frame.reason, frame.code),
                    );
                    return Err(CdpError::Disconnected(format!(
                        "peer closed the connection while waiting for {operation}: {reason}"
                    )));
                }
                Err(error) => return Err(read_error(error, operation, timeout)),
            }
        }
    }

    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), CdpError> {
        match self.ws.get_mut() {
            MaybeTlsStream::Plain(stream) => stream.set_read_timeout(timeout).map_err(CdpError::Io),
            _ => Err(CdpError::WebSocket(
                "read timeouts require a plain TCP WebSocket; TLS streams are not supported"
                    .to_owned(),
            )),
        }
    }
}

/// A page target reported by Chromium's `/json/list` endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTarget {
    /// CDP target id.
    pub id: String,
    /// Target type; always `page` for values returned by
    /// [`ChromiumProcess::page_targets`].
    pub target_type: String,
    /// Current target URL.
    pub url: String,
    /// Current document title.
    pub title: String,
    /// Page WebSocket URL when Chromium reports one.
    pub web_socket_debugger_url: Option<String>,
}

/// A locally launched headless Chromium process with its own profile directory.
///
/// Dropping the value kills the process, waits for it, and removes the profile
/// directory on a best-effort basis.
#[derive(Debug)]
pub struct ChromiumProcess {
    child: Option<Child>,
    profile_dir: PathBuf,
    persistent_profile: bool,
    port: u16,
    browser_ws_url: String,
    http_endpoint: String,
}

struct LaunchSettings {
    binary: PathBuf,
    profile_dir: PathBuf,
    persistent: bool,
    headed: bool,
    disable_extensions: bool,
    user_agent: Option<String>,
}

impl LaunchSettings {
    fn from_env() -> Result<Self, CdpError> {
        let binary = chromium_binary();
        let persistent_profile = std::env::var_os(PROFILE_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let persistent = persistent_profile.is_some();
        let profile_dir = persistent_profile.unwrap_or_else(unique_profile_dir);
        fs::create_dir_all(&profile_dir).map_err(|error| {
            CdpError::Launch(format!(
                "could not create profile directory {}: {error}",
                profile_dir.display()
            ))
        })?;

        let active_port_path = profile_dir.join("DevToolsActivePort");
        match fs::remove_file(&active_port_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(CdpError::Launch(format!(
                    "could not clear stale {}: {error}",
                    active_port_path.display()
                )));
            }
        }

        let headed = env_flag(HEADED_ENV);
        if headed && cfg!(target_os = "linux") && !has_display() {
            return Err(CdpError::Launch(format!(
                "{HEADED_ENV} is set but neither DISPLAY nor WAYLAND_DISPLAY is available"
            )));
        }
        Ok(Self {
            binary,
            profile_dir,
            persistent,
            headed,
            disable_extensions: env_flag(DISABLE_EXTENSIONS_ENV),
            user_agent: std::env::var("BROWSER_STATE_USER_AGENT")
                .ok()
                .filter(|value| !value.is_empty()),
        })
    }
}

impl ChromiumProcess {
    /// Launches headless Chromium on `about:blank`.
    pub fn launch() -> Result<Self, CdpError> {
        Self::launch_with_url("about:blank")
    }

    /// Launches Chromium and opens `url` as the initial page.
    ///
    /// The browser is headless unless [`HEADED_ENV`] is truthy. Set
    /// [`PROFILE_ENV`] to reuse a persistent profile, [`DISABLE_EXTENSIONS_ENV`]
    /// to suppress profile extensions, `BROWSER_STATE_CHROMIUM` to choose a
    /// binary, and `BROWSER_STATE_USER_AGENT` to override the advertised user
    /// agent. Without `BROWSER_STATE_CHROMIUM`, `/usr/bin/chromium` is used when
    /// present, falling back to `chromium` on `PATH`.
    pub fn launch_with_url(url: &str) -> Result<Self, CdpError> {
        let LaunchSettings {
            binary,
            profile_dir,
            persistent,
            headed,
            disable_extensions,
            user_agent,
        } = LaunchSettings::from_env()?;

        let mut command = Command::new(&binary);
        command
            .args(chromium_arguments(&profile_dir, headed, disable_extensions))
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(user_agent) = user_agent {
            command.arg(format!("--user-agent={user_agent}"));
        }

        let active_port_path = profile_dir.join("DevToolsActivePort");
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                if !persistent {
                    let _ = fs::remove_dir_all(&profile_dir);
                }
                return Err(CdpError::Launch(format!(
                    "could not spawn {}: {error}",
                    binary.display()
                )));
            }
        };

        let deadline = Instant::now() + LAUNCH_DEADLINE;
        loop {
            let last_problem = match fs::read_to_string(&active_port_path) {
                Ok(contents) => match parse_devtools_active_port(&contents) {
                    Ok((port, browser_path)) => {
                        let browser_ws_url = format!("ws://127.0.0.1:{port}{browser_path}");
                        let http_endpoint = format!("http://127.0.0.1:{port}");
                        return Ok(Self {
                            child: Some(child),
                            profile_dir,
                            persistent_profile: persistent,
                            port,
                            browser_ws_url,
                            http_endpoint,
                        });
                    }
                    Err(error) => error.to_string(),
                },
                Err(error) => error.to_string(),
            };

            match child.try_wait() {
                Ok(Some(status)) => {
                    if !persistent {
                        let _ = fs::remove_dir_all(&profile_dir);
                    }
                    return Err(CdpError::Launch(format!(
                        "Chromium exited before exposing a DevTools port ({status}); last problem: {last_problem}"
                    )));
                }
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    if !persistent {
                        let _ = fs::remove_dir_all(&profile_dir);
                    }
                    return Err(CdpError::Launch(format!(
                        "could not poll Chromium process: {error}"
                    )));
                }
            }

            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                if !persistent {
                    let _ = fs::remove_dir_all(&profile_dir);
                }
                return Err(CdpError::Launch(format!(
                    "timed out after {LAUNCH_DEADLINE:?} waiting for {}; last problem: {last_problem}",
                    active_port_path.display()
                )));
            }
            thread::sleep(LAUNCH_POLL_INTERVAL);
        }
    }

    /// Browser-level WebSocket URL from `DevToolsActivePort`.
    #[must_use]
    pub fn browser_ws_url(&self) -> &str {
        &self.browser_ws_url
    }

    /// Base HTTP endpoint, for example `http://127.0.0.1:41234`.
    #[must_use]
    pub fn http_endpoint(&self) -> &str {
        &self.http_endpoint
    }

    /// Directory holding the browser profile.
    #[must_use]
    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }

    /// Whether the profile survives this process.
    #[must_use]
    pub const fn persistent_profile(&self) -> bool {
        self.persistent_profile
    }

    /// Fetches page targets from `/json/list` using a minimal HTTP/1.1 request.
    ///
    /// Only entries with `"type": "page"` are returned. An empty page list is an
    /// explicit error rather than an empty success, and entries without a
    /// `webSocketDebuggerUrl` keep that fact visible as `None`.
    pub fn page_targets(&self) -> Result<Vec<PageTarget>, CdpError> {
        let url = format!("{}/json/list", self.http_endpoint);
        let body = http_get(self.port, "/json/list", &url)?;
        let targets = parse_page_targets(&body, &url)?;
        if targets.is_empty() {
            return Err(CdpError::InvalidResponse(format!(
                "no page targets reported by {url}"
            )));
        }
        Ok(targets)
    }
}

impl Drop for ChromiumProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !self.persistent_profile {
            let _ = fs::remove_dir_all(&self.profile_dir);
        }
    }
}

fn request_message(id: u64, method: &str, params: Value, session_id: Option<&str>) -> String {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::from(id));
    object.insert("method".to_owned(), Value::from(method));
    object.insert("params".to_owned(), params);
    if let Some(session_id) = session_id {
        object.insert("sessionId".to_owned(), Value::from(session_id));
    }
    Value::Object(object).to_string()
}

fn event_from_value(value: &Value) -> Result<Option<CdpEvent>, CdpError> {
    let Some(object) = value.as_object() else {
        return Err(CdpError::InvalidResponse(format!(
            "CDP message is not a JSON object: {value}"
        )));
    };
    let Some(method) = object.get("method") else {
        return Ok(None);
    };
    let method = method.as_str().ok_or_else(|| {
        CdpError::InvalidResponse(format!("CDP event has a non-string method: {value}"))
    })?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    let session_id = match object.get("sessionId") {
        Some(Value::String(session_id)) => Some(session_id.clone()),
        Some(_) => {
            return Err(CdpError::InvalidResponse(format!(
                "CDP event has a non-string sessionId: {value}"
            )));
        }
        None => None,
    };
    Ok(Some(CdpEvent {
        method: method.to_owned(),
        params,
        session_id,
    }))
}

fn protocol_error_message(error: &Value) -> String {
    let mut message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("unknown CDP error")
        .to_owned();
    if let Some(code) = error.get("code").and_then(Value::as_i64) {
        let _ = write!(message, " (code {code})");
    }
    if let Some(data) = error.get("data").filter(|value| !value.is_null()) {
        let _ = write!(message, ": {data}");
    }
    message
}

fn websocket_error(url: &str, error: tungstenite::Error) -> CdpError {
    match error {
        tungstenite::Error::Io(error) => CdpError::Io(error),
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
            CdpError::Disconnected(format!("{url}: connection is closed"))
        }
        other => CdpError::WebSocket(format!("{url}: {other}")),
    }
}

fn write_error(method: &str, error: tungstenite::Error) -> CdpError {
    match error {
        tungstenite::Error::Io(error) => CdpError::Io(error),
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
            CdpError::Disconnected(format!("connection closed before {method} was sent"))
        }
        other => CdpError::WebSocket(format!("could not send {method}: {other}")),
    }
}

fn read_error(error: tungstenite::Error, operation: &str, timeout: Option<Duration>) -> CdpError {
    match error {
        tungstenite::Error::Io(error)
            if error.kind() == io::ErrorKind::WouldBlock
                || error.kind() == io::ErrorKind::TimedOut =>
        {
            match timeout {
                Some(duration) => CdpError::Timeout {
                    duration,
                    operation: operation.to_owned(),
                },
                None => CdpError::WebSocket(format!(
                    "unexpected read timeout while waiting for {operation}: {error}"
                )),
            }
        }
        other => websocket_error(operation, other),
    }
}

/// Parses the first two lines of `DevToolsActivePort` into a port and browser
/// WebSocket path.
fn parse_devtools_active_port(contents: &str) -> Result<(u16, String), CdpError> {
    let mut lines = contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let port = lines
        .next()
        .ok_or_else(|| CdpError::InvalidResponse("DevToolsActivePort is empty".to_owned()))?
        .parse::<u16>()
        .map_err(|error| {
            CdpError::InvalidResponse(format!("invalid DevToolsActivePort port: {error}"))
        })?;
    let path = lines.next().ok_or_else(|| {
        CdpError::InvalidResponse("DevToolsActivePort has no browser WebSocket path".to_owned())
    })?;
    if !path.starts_with('/') {
        return Err(CdpError::InvalidResponse(format!(
            "DevToolsActivePort browser path is not absolute: {path}"
        )));
    }
    Ok((port, path.to_owned()))
}

fn chromium_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("BROWSER_STATE_CHROMIUM") {
        return PathBuf::from(path);
    }
    if Path::new("/usr/bin/chromium").is_file() {
        PathBuf::from("/usr/bin/chromium")
    } else {
        PathBuf::from("chromium")
    }
}

fn chromium_arguments(profile_dir: &Path, headed: bool, disable_extensions: bool) -> Vec<String> {
    let mut arguments = Vec::new();
    if !headed {
        arguments.push("--headless=new".to_owned());
    }
    arguments.extend([
        "--no-sandbox".to_owned(),
        "--disable-gpu".to_owned(),
        "--disable-dev-shm-usage".to_owned(),
        "--no-first-run".to_owned(),
        format!("--window-size={VIEWPORT_WIDTH},{VIEWPORT_HEIGHT}"),
        "--force-device-scale-factor=1".to_owned(),
        "--remote-debugging-port=0".to_owned(),
        format!("--user-data-dir={}", profile_dir.display()),
    ]);
    if disable_extensions {
        arguments.push("--disable-extensions".to_owned());
    }
    arguments
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

fn has_display() -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

fn unique_profile_dir() -> PathBuf {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let unique = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(format!(
        "browser-state-cdp-{}-{nanos}-{unique}",
        std::process::id()
    ))
}

fn http_get(port: u16, path: &str, url: &str) -> Result<Vec<u8>, CdpError> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        TcpStream::connect_timeout(&address, HTTP_TIMEOUT).map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("connect: {error}"),
        })?;
    stream
        .set_read_timeout(Some(HTTP_TIMEOUT))
        .map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("set read timeout: {error}"),
        })?;
    stream
        .set_write_timeout(Some(HTTP_TIMEOUT))
        .map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("set write timeout: {error}"),
        })?;

    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("write request: {error}"),
        })?;

    let mut response = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                response.extend_from_slice(&buffer[..read]);
                if response_is_complete(&response) {
                    break;
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                if response_is_complete(&response) {
                    break;
                }
                return Err(CdpError::Http {
                    url: url.to_owned(),
                    reason: format!(
                        "timed out reading response after {} bytes: {error}",
                        response.len()
                    ),
                });
            }
            Err(error) => {
                return Err(CdpError::Http {
                    url: url.to_owned(),
                    reason: format!("read response: {error}"),
                });
            }
        }
    }
    parse_http_response(&response, url)
}

/// Returns whether `raw` already contains a complete framed HTTP response.
fn response_is_complete(raw: &[u8]) -> bool {
    let Some((head, body)) = split_http_head(raw) else {
        return false;
    };
    let Ok(head) = std::str::from_utf8(head) else {
        return false;
    };
    let mut content_length = None;
    let mut chunked = false;
    for line in head.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("content-length") {
            content_length = value.trim().parse::<usize>().ok();
        }
        if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
    }
    if chunked {
        chunked_body_is_complete(body)
    } else if let Some(length) = content_length {
        body.len() >= length
    } else {
        false
    }
}

fn chunked_body_is_complete(mut data: &[u8]) -> bool {
    loop {
        let Some(line_end) = find_subslice(data, b"\r\n") else {
            return false;
        };
        let Ok(size_text) = std::str::from_utf8(&data[..line_end]) else {
            return false;
        };
        let Ok(size) = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
        else {
            return false;
        };
        data = &data[line_end + 2..];
        if size == 0 {
            return true;
        }
        if data.len() < size + 2 {
            return false;
        }
        data = &data[size + 2..];
    }
}

fn split_http_head(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(index) = find_subslice(raw, b"\r\n\r\n") {
        Some((&raw[..index], &raw[index + 4..]))
    } else {
        find_subslice(raw, b"\n\n").map(|index| (&raw[..index], &raw[index + 2..]))
    }
}

/// Parses a minimal HTTP/1.1 response and returns its body after checking for a
/// 200 status. Supports `Content-Length` and chunked framing.
fn parse_http_response(raw: &[u8], url: &str) -> Result<Vec<u8>, CdpError> {
    let (head, rest) = split_http_head(raw).ok_or_else(|| CdpError::Http {
        url: url.to_owned(),
        reason: "response has no header terminator".to_owned(),
    })?;

    let head = std::str::from_utf8(head).map_err(|error| CdpError::Http {
        url: url.to_owned(),
        reason: format!("response headers are not UTF-8: {error}"),
    })?;
    let mut lines = head.lines();
    let status_line = lines.next().ok_or_else(|| CdpError::Http {
        url: url.to_owned(),
        reason: "response has no status line".to_owned(),
    })?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| CdpError::Http {
            url: url.to_owned(),
            reason: format!("malformed status line: {status_line}"),
        })?
        .parse::<u16>()
        .map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("invalid HTTP status: {error}"),
        })?;

    let mut content_length = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(CdpError::Http {
                url: url.to_owned(),
                reason: format!("malformed response header: {line}"),
            });
        };
        if name.eq_ignore_ascii_case("content-length") {
            content_length =
                Some(
                    value
                        .trim()
                        .parse::<usize>()
                        .map_err(|error| CdpError::Http {
                            url: url.to_owned(),
                            reason: format!("invalid Content-Length: {error}"),
                        })?,
                );
        }
        if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
    }

    if status != 200 {
        return Err(CdpError::Http {
            url: url.to_owned(),
            reason: format!("HTTP status {status}"),
        });
    }

    if chunked {
        return decode_chunked(rest, url);
    }
    if let Some(length) = content_length {
        if rest.len() < length {
            return Err(CdpError::Http {
                url: url.to_owned(),
                reason: format!(
                    "body is shorter than Content-Length: {} < {length}",
                    rest.len()
                ),
            });
        }
        return Ok(rest[..length].to_vec());
    }
    Ok(rest.to_vec())
}

fn decode_chunked(mut data: &[u8], url: &str) -> Result<Vec<u8>, CdpError> {
    let mut decoded = Vec::new();
    loop {
        let Some(line_end) = find_subslice(data, b"\r\n") else {
            return Err(CdpError::Http {
                url: url.to_owned(),
                reason: "chunked body has no size line terminator".to_owned(),
            });
        };
        let size_text = std::str::from_utf8(&data[..line_end]).map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("chunk size is not UTF-8: {error}"),
        })?;
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|error| CdpError::Http {
            url: url.to_owned(),
            reason: format!("invalid chunk size {size_text:?}: {error}"),
        })?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(decoded);
        }
        if data.len() < size + 2 {
            return Err(CdpError::Http {
                url: url.to_owned(),
                reason: format!("chunk of {size} bytes is truncated"),
            });
        }
        decoded.extend_from_slice(&data[..size]);
        if &data[size..size + 2] != b"\r\n" {
            return Err(CdpError::Http {
                url: url.to_owned(),
                reason: "chunk is not followed by CRLF".to_owned(),
            });
        }
        data = &data[size + 2..];
    }
}

fn parse_page_targets(body: &[u8], source: &str) -> Result<Vec<PageTarget>, CdpError> {
    let value: Value = serde_json::from_slice(body).map_err(|error| {
        CdpError::InvalidResponse(format!("invalid target list JSON from {source}: {error}"))
    })?;
    let entries = value.as_array().ok_or_else(|| {
        CdpError::InvalidResponse(format!("target list from {source} is not a JSON array"))
    })?;

    let mut pages = Vec::new();
    for entry in entries {
        let object = entry.as_object().ok_or_else(|| {
            CdpError::InvalidResponse(format!(
                "target entry from {source} is not an object: {entry}"
            ))
        })?;
        let target_type = required_string(object, "type", source)?;
        if target_type != "page" {
            continue;
        }
        pages.push(PageTarget {
            id: required_string(object, "id", source)?.to_owned(),
            target_type: target_type.to_owned(),
            url: optional_string(object, "url")
                .unwrap_or_default()
                .to_owned(),
            title: optional_string(object, "title")
                .unwrap_or_default()
                .to_owned(),
            web_socket_debugger_url: optional_string(object, "webSocketDebuggerUrl")
                .map(ToOwned::to_owned),
        });
    }
    Ok(pages)
}

fn required_string<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    source: &str,
) -> Result<&'a str, CdpError> {
    object.get(key).and_then(Value::as_str).ok_or_else(|| {
        CdpError::InvalidResponse(format!(
            "target entry from {source} has no string {key:?} field"
        ))
    })
}

fn optional_string<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_devtools_active_port_with_browser_path() {
        let (port, path) =
            parse_devtools_active_port("41234\n/devtools/browser/abc-def\n").expect("parse");
        assert_eq!(port, 41234);
        assert_eq!(path, "/devtools/browser/abc-def");
    }

    #[test]
    fn parses_devtools_active_port_with_crlf_and_blank_lines() {
        let (port, path) =
            parse_devtools_active_port("\r\n9222\r\n/devtools/browser/x\r\n").expect("parse");
        assert_eq!(port, 9222);
        assert_eq!(path, "/devtools/browser/x");
    }

    #[test]
    fn rejects_devtools_active_port_without_browser_path() {
        let error = parse_devtools_active_port("9222\n").expect_err("missing path must fail");
        assert!(matches!(error, CdpError::InvalidResponse(_)));
    }

    #[test]
    fn rejects_devtools_active_port_with_relative_path() {
        let error = parse_devtools_active_port("9222\ndevtools/browser/x\n")
            .expect_err("relative path must fail");
        assert!(matches!(error, CdpError::InvalidResponse(_)));
    }

    #[test]
    fn rejects_devtools_active_port_with_non_numeric_port() {
        let error = parse_devtools_active_port("http\n/devtools/browser/x\n")
            .expect_err("non-numeric port must fail");
        assert!(matches!(error, CdpError::InvalidResponse(_)));
    }

    #[test]
    fn parses_content_length_response() {
        let raw =
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n[]";
        let body = parse_http_response(raw, "http://127.0.0.1:1/json/list").expect("parse");
        assert_eq!(body, b"[]");
    }

    #[test]
    fn parses_chunked_response() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n[]\r\n0\r\n\r\n";
        let body = parse_http_response(raw, "http://127.0.0.1:1/json/list").expect("parse");
        assert_eq!(body, b"[]");
    }

    #[test]
    fn detects_complete_http_responses_while_streaming() {
        let headers = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n";
        assert!(!response_is_complete(headers));
        let mut partial = headers.to_vec();
        partial.extend_from_slice(b"[");
        assert!(!response_is_complete(&partial));
        partial.extend_from_slice(b"]");
        assert!(response_is_complete(&partial));

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n[]\r\n";
        assert!(!response_is_complete(chunked));
        let mut complete = chunked.to_vec();
        complete.extend_from_slice(b"0\r\n\r\n");
        assert!(response_is_complete(&complete));
    }

    #[test]
    fn rejects_non_200_response() {
        let raw = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        let error =
            parse_http_response(raw, "http://127.0.0.1:1/json/list").expect_err("must fail");
        assert!(matches!(error, CdpError::Http { .. }));
    }

    #[test]
    fn rejects_truncated_content_length_response() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n[]";
        let error =
            parse_http_response(raw, "http://127.0.0.1:1/json/list").expect_err("must fail");
        assert!(matches!(error, CdpError::Http { .. }));
    }

    #[test]
    fn parses_only_page_targets_and_ignores_other_types() {
        let body = br#"[
            {
                "id": "page-1",
                "type": "page",
                "url": "data:text/html,<title>fixture</title>",
                "title": "fixture",
                "webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/page-1"
            },
            {"id": "worker-1", "type": "service_worker", "url": "x", "title": ""}
        ]"#;
        let targets = parse_page_targets(body, "test").expect("parse");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "page-1");
        assert_eq!(targets[0].target_type, "page");
        assert_eq!(targets[0].title, "fixture");
        assert_eq!(
            targets[0].web_socket_debugger_url.as_deref(),
            Some("ws://127.0.0.1:1/devtools/page/page-1")
        );
    }

    #[test]
    fn keeps_missing_page_websocket_url_visible() {
        let body = br#"[{"id": "page-1", "type": "page", "url": "about:blank", "title": ""}]"#;
        let targets = parse_page_targets(body, "test").expect("parse");
        assert_eq!(targets[0].web_socket_debugger_url, None);
    }

    #[test]
    fn rejects_target_list_that_is_not_an_array() {
        let error = parse_page_targets(br#"{"id":"page-1"}"#, "test").expect_err("must fail");
        assert!(matches!(error, CdpError::InvalidResponse(_)));
    }

    #[test]
    fn rejects_page_target_without_id() {
        let error = parse_page_targets(br#"[{"type":"page","url":"about:blank"}]"#, "test")
            .expect_err("must fail");
        assert!(matches!(error, CdpError::InvalidResponse(_)));
    }

    #[test]
    fn builds_session_request_with_session_id() {
        let message = request_message(7, "Runtime.evaluate", Value::Null, Some("session-1"));
        let value: Value = serde_json::from_str(&message).expect("JSON");
        assert_eq!(value["id"], 7);
        assert_eq!(value["method"], "Runtime.evaluate");
        assert_eq!(value["sessionId"], "session-1");
        assert!(value["params"].is_null());
    }

    #[test]
    fn leaves_session_id_out_for_browser_request() {
        let message = request_message(1, "Target.getTargets", Value::Null, None);
        let value: Value = serde_json::from_str(&message).expect("JSON");
        assert!(value.get("sessionId").is_none());
    }

    #[test]
    fn parses_event_with_session_id() {
        let value = serde_json::json!({
            "method": "Page.loadEventFired",
            "params": {"timestamp": 1.0},
            "sessionId": "session-1"
        });
        let event = event_from_value(&value).expect("parse").expect("event");
        assert_eq!(event.method, "Page.loadEventFired");
        assert_eq!(event.session_id.as_deref(), Some("session-1"));
    }

    #[test]
    fn ignores_non_event_messages() {
        let value = serde_json::json!({"id": 1, "result": {}});
        assert!(event_from_value(&value).expect("parse").is_none());
    }

    #[test]
    fn formats_protocol_error_with_code_and_data() {
        let error = serde_json::json!({
            "code": -32000,
            "message": "Target closed",
            "data": "extra"
        });
        let message = protocol_error_message(&error);
        assert_eq!(message, "Target closed (code -32000): \"extra\"");
    }

    #[test]
    fn default_arguments_are_headless_with_the_profile() {
        let arguments = chromium_arguments(Path::new("/tmp/bs-profile"), false, false);
        assert!(
            arguments
                .iter()
                .any(|argument| argument == "--headless=new")
        );
        assert!(
            arguments
                .iter()
                .any(|argument| argument == "--user-data-dir=/tmp/bs-profile")
        );
        assert!(
            !arguments
                .iter()
                .any(|argument| argument == "--disable-extensions")
        );
    }

    fn process_with_profile(profile_dir: PathBuf, persistent_profile: bool) -> ChromiumProcess {
        ChromiumProcess {
            child: None,
            profile_dir,
            persistent_profile,
            port: 0,
            browser_ws_url: String::new(),
            http_endpoint: String::new(),
        }
    }

    #[test]
    fn drop_removes_a_temporary_profile_and_keeps_a_persistent_one() {
        let temporary = std::env::temp_dir().join(format!(
            "browser-state-drop-temporary-{}",
            std::process::id()
        ));
        fs::create_dir_all(&temporary).expect("create temporary profile");
        drop(process_with_profile(temporary.clone(), false));
        assert!(!temporary.exists(), "temporary profile was not removed");

        let persistent = std::env::temp_dir().join(format!(
            "browser-state-drop-persistent-{}",
            std::process::id()
        ));
        fs::create_dir_all(&persistent).expect("create persistent profile");
        drop(process_with_profile(persistent.clone(), true));
        assert!(persistent.exists(), "persistent profile was removed");
        let _ = fs::remove_dir_all(persistent);
    }

    #[test]
    fn headed_arguments_omit_headless_and_can_disable_extensions() {
        let arguments = chromium_arguments(Path::new("/tmp/bs-profile"), true, true);
        assert!(
            !arguments
                .iter()
                .any(|argument| argument == "--headless=new")
        );
        assert!(
            arguments
                .iter()
                .any(|argument| argument == "--disable-extensions")
        );
        assert!(
            arguments
                .iter()
                .any(|argument| argument == "--user-data-dir=/tmp/bs-profile")
        );
    }
}
