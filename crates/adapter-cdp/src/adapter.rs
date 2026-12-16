//! The direct-CDP [`BrowserAdapter`] implementation.
//!
//! The adapter owns one browser WebSocket, attaches to page targets lazily with
//! flat sessions, and translates CDP state into the transport-neutral records in
//! `state-core`. It never hides a routing gap: frames it cannot capture become
//! capture issues, and events it cannot attribute become explicit resync
//! signals.

mod child;
mod document_wait;
mod frame_input;
mod mirror;
mod option_scope;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use adapter_api::{
    AdapterError, AdapterEvent, AdapterEventKind, BrowserAdapter, Capabilities, Capability,
    CaptureRequest, DispatchReceipt, DispatchRequest, EvalOutcome, EvalWorld, FrameInfo, Input,
    LiveClickPoint, MouseButton, Support, TargetInfo, TargetKind, TargetValidation,
    ValidatedMaterial, WaitOutcome, WaitPredicate,
};
use serde_json::{Value, json};
use state_core::capture::{
    AxNodeCapture, CaptureIssue, CaptureIssueKind, DocumentCapture, PageCapture, ScopeEvidence,
};
use state_core::coverage::{Consistency, Coverage, DataKind, ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, NodeRef, TargetId};

use crate::cdp::{CDP_URL_ENV, CdpClient, CdpError, CdpEvent, ChromiumProcess};
use crate::parse::{
    ParsedDocument, dedup_ax, link_ax, missing_ax_parents, parse_ax, parse_snapshot,
};

/// Default deadline for [`BrowserAdapter::wait`].
const DEFAULT_WAIT: Duration = Duration::from_secs(10);
/// Poll interval for bounded waits.
const WAIT_POLL: Duration = Duration::from_millis(25);
/// Maximum buffered adapter events before a [`AdapterEventKind::QueueOverflow`].
const MAX_EVENT_QUEUE: usize = 1024;
/// Target used for adapter-wide signals that cannot be attributed.
const UNROUTED_TARGET: TargetId = TargetId::new(0);
/// Why OOPIF routing is only partial in this revision.
const INPUT_TIMEOUT: Duration = Duration::from_secs(5);
/// Why OOPIF routing is only partial in this revision.
const OOPIF_REASON: &str =
    "only direct out-of-process children with verified page owners are supported";
/// Environment variable naming a JSON file of cookies to seed before navigation.
///
/// The live comparison uses this to start both arms from the same consent
/// state: a fresh profile would otherwise show a cookie banner that covers the
/// page controls the task requires. Seeding is explicit and limited to the
/// recorded cookies; it does not reuse a browsing session, and the seed file
/// names the origin it applies to.
pub const COOKIE_SEED_ENV: &str = "BROWSER_STATE_COOKIE_SEED";

/// A direct CDP browser adapter.
pub struct CdpAdapter {
    mirror: Option<mirror::Mirror>,
    process: Option<ChromiumProcess>,
    client: CdpClient,
    start: Instant,
    last_drained: Option<Timestamp>,
    connection_epoch: ConnectionEpoch,
    capabilities: Capabilities,
    target_id_by_cdp: HashMap<String, TargetId>,
    target_by_id: BTreeMap<TargetId, TargetState>,
    frame_id_by_key: HashMap<(TargetId, String), FrameId>,
    frames: BTreeMap<FrameId, FrameState>,
    main_frames: BTreeMap<TargetId, FrameId>,
    oopif_frames: OopifInventory,
    session_targets: HashMap<String, TargetId>,
    captured_frames: BTreeSet<(TargetId, FrameId)>,
    pending_loaders: BTreeMap<TargetId, String>,
    pending_network: BTreeMap<TargetId, BTreeSet<String>>,
    network_last_activity: BTreeMap<TargetId, Instant>,
    events: VecDeque<AdapterEvent>,
    next_target: u64,
    next_frame: u64,
    disconnected_pending: bool,
}

/// Target.getTargets is browser-wide, even when capture is tab-local.
/// parentId identifies a parent target; parentFrameId is not the child.
#[derive(Default)]
struct OopifInventory {
    direct: BTreeMap<String, String>,
    parents: BTreeMap<String, Option<String>>,
    pages: BTreeSet<String>,
}

impl OopifInventory {
    fn from_infos(infos: &[Value]) -> Self {
        let mut inventory = Self::default();
        for info in infos {
            let Some(id) = info["targetId"].as_str() else {
                continue;
            };
            match info["type"].as_str() {
                Some("page") => {
                    inventory.pages.insert(id.to_owned());
                }
                Some("iframe") => {
                    if let Some(parent) = info["parentId"].as_str()
                        && info["parentFrameId"].as_str() == Some(parent)
                    {
                        inventory.direct.insert(id.into(), parent.into());
                    }
                    inventory
                        .parents
                        .insert(id.to_owned(), info["parentId"].as_str().map(str::to_owned));
                }
                _ => {}
            }
        }
        inventory
    }

    fn relevant(&self, selected: &BTreeSet<&str>) -> usize {
        self.parents
            .keys()
            .filter(|id| {
                let mut current = id.as_str();
                // Only a chain ending at another enumerated page can be excluded.
                // Missing parents and cycles remain possible capture gaps.
                for _ in 0..self.parents.len() {
                    let Some(Some(parent)) = self.parents.get(current) else {
                        break;
                    };
                    if self.pages.contains(parent) {
                        return selected.contains(parent.as_str());
                    }
                    current = parent;
                }
                true
            })
            .count()
    }
}

struct TargetState {
    cdp_id: String,
    kind: TargetKind,
    url: String,
    title: String,
    present: bool,
    session: Option<String>,
    accessibility_enabled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FramePresence {
    Attached,
    PendingDetach,
    ReportedDetach,
}

struct FrameState {
    target: TargetId,
    parent: Option<FrameId>,
    loader_id: Option<String>,
    url: String,
    epoch: DocumentEpoch,
    presence: FramePresence,
}

impl FrameState {
    fn detached(&self) -> bool {
        self.presence != FramePresence::Attached
    }

    fn detach(&mut self) {
        if !self.detached() {
            self.presence = FramePresence::PendingDetach;
            self.epoch = DocumentEpoch::new(self.epoch.get() + 1);
        }
    }
}

struct FrameEntry {
    cdp_id: String,
    parent_id: Option<String>,
    loader_id: String,
    url: String,
}

#[derive(Default)]
struct CaptureAccumulator {
    documents: Vec<DocumentCapture>,
    ax_nodes: Vec<AxNodeCapture>,
    ax_by_target: BTreeMap<TargetId, std::ops::Range<usize>>,
    issues: Vec<CaptureIssue>,
    captured_frames: BTreeSet<(TargetId, FrameId)>,
    captured_epochs: BTreeMap<(TargetId, FrameId), DocumentEpoch>,
}

impl CaptureAccumulator {
    // Keep wire order in the single forest and index target-local slices
    // for linking. Backend and AX IDs may repeat on another target.
    fn append_ax(&mut self, target: TargetId, nodes: Vec<AxNodeCapture>) {
        let start = self.ax_nodes.len();
        if start == 0 {
            self.ax_nodes = nodes;
        } else {
            self.ax_nodes.extend(nodes);
        }
        self.ax_by_target.insert(target, start..self.ax_nodes.len());
    }

    fn link_accessibility(&mut self) -> usize {
        let mut missing_parents = 0;
        for (&target, range) in &self.ax_by_target {
            let nodes = &self.ax_nodes[range.clone()];
            link_ax(&mut self.documents, target, nodes);
            missing_parents += missing_ax_parents(nodes);
        }
        missing_parents
    }

    fn missing_targets(&mut self, request: &CaptureRequest) {
        let reason = request.targets.as_deref().map_or_else(
            || "no page targets were reported; capture cannot report a fresh page".to_owned(),
            |requested| format!(
                "requested page target(s) {requested:?} were not reported; capture cannot report a fresh page"
            ),
        );
        self.issue(CaptureIssueKind::UnsupportedData, reason);
    }

    fn issue(&mut self, kind: CaptureIssueKind, reason: String) {
        self.issues.push(issue(kind, reason));
    }
}

impl CdpAdapter {
    /// Opens a browser on `about:blank` and connects to it.
    pub fn launch() -> Result<Self, CdpError> {
        Self::launch_with_url("about:blank")
    }

    /// Opens a browser on `url` and connects to it.
    ///
    /// Set [`CDP_URL_ENV`] to attach to an existing browser instead of
    /// launching one; an attached browser is left running on drop and must
    /// expose at least one page target. Set [`COOKIE_SEED_ENV`] to apply a JSON
    /// cookie seed before the first navigation. An unset or empty value leaves
    /// the profile untouched.
    pub fn launch_with_url(url: &str) -> Result<Self, CdpError> {
        if let Some(browser_ws_url) = cdp_url()? {
            let client = CdpClient::connect(&browser_ws_url)?;
            let mut adapter = Self::new(None, client);
            let has_page = adapter
                .targets()
                .map_err(|error| {
                    CdpError::Launch(format!("could not list targets on {CDP_URL_ENV}: {error}"))
                })?
                .iter()
                .any(|target| target.kind == TargetKind::Page);
            if !has_page {
                return Err(CdpError::Launch(format!(
                    "{CDP_URL_ENV} has no page target"
                )));
            }
            adapter
                .apply_cookie_seed()
                .map_err(|error| CdpError::Launch(format!("cookie seed failed: {error}")))?;
            return Ok(adapter);
        }
        let process = ChromiumProcess::launch_with_url(url)?;
        let client = CdpClient::connect(process.browser_ws_url())?;
        let mut adapter = Self::new(Some(process), client);
        adapter
            .apply_cookie_seed()
            .map_err(|error| CdpError::Launch(format!("cookie seed failed: {error}")))?;
        Ok(adapter)
    }

    /// Applies the configured cookie seed to the first page target.
    fn apply_cookie_seed(&mut self) -> Result<usize, AdapterError> {
        let Some(path) = std::env::var_os(COOKIE_SEED_ENV).filter(|value| !value.is_empty()) else {
            return Ok(0);
        };
        let path = Path::new(&path);
        let cookies = read_cookie_seed(path).map_err(|reason| AdapterError::InvalidResponse {
            operation: format!("cookie seed {}", path.display()),
            reason,
        })?;
        if cookies.is_empty() {
            return Ok(0);
        }
        let target = self
            .targets()?
            .into_iter()
            .find(|target| target.kind == TargetKind::Page)
            .ok_or_else(|| AdapterError::Protocol {
                method: "cookie seed".to_owned(),
                message: "no page target to seed".to_owned(),
            })?;
        let session = self.ensure_session(target.target)?;
        for cookie in &cookies {
            self.call(Some(&session), "Network.setCookie", cookie.clone())?;
        }
        Ok(cookies.len())
    }

    /// Connects to an existing browser WebSocket endpoint.
    pub fn connect(browser_ws_url: &str) -> Result<Self, CdpError> {
        let client = CdpClient::connect(browser_ws_url)?;
        Ok(Self::new(None, client))
    }

    fn new(process: Option<ChromiumProcess>, client: CdpClient) -> Self {
        let mut capabilities = Capabilities::new();
        for capability in [
            Capability::Targets,
            Capability::Frames,
            Capability::DomSnapshot,
            Capability::Accessibility,
            Capability::Layout,
            Capability::DomEvents,
            Capability::AccessibilityEvents,
            Capability::NodeValidation,
            Capability::HitTest,
            Capability::PointerInput,
            Capability::Screenshot,
            Capability::Upload,
            Capability::KeyboardInput,
            Capability::Navigation,
            Capability::Waits,
            Capability::JavaScript,
        ] {
            capabilities.support(capability);
        }
        capabilities.insert(
            Capability::OopifRouting,
            Support::Partial(OOPIF_REASON.to_owned()),
        );

        Self {
            mirror: mirror::Mirror::configured(),
            process,
            client,
            start: Instant::now(),
            last_drained: None,
            connection_epoch: ConnectionEpoch::new(1),
            capabilities,
            target_id_by_cdp: HashMap::new(),
            target_by_id: BTreeMap::new(),
            frame_id_by_key: HashMap::new(),
            frames: BTreeMap::new(),
            main_frames: BTreeMap::new(),
            oopif_frames: OopifInventory::default(),
            session_targets: HashMap::new(),
            captured_frames: BTreeSet::new(),
            pending_loaders: BTreeMap::new(),
            pending_network: BTreeMap::new(),
            network_last_activity: BTreeMap::new(),
            events: VecDeque::new(),
            next_target: 1,
            next_frame: 1,
            disconnected_pending: false,
        }
    }

    fn now(&self) -> Timestamp {
        let millis = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        Timestamp::from_millis(millis)
    }

    fn capture_start(&self) -> Timestamp {
        // The builder conservatively includes the first millisecond. Only
        // separate events already handed to the engine. Events queued during
        // the barrier are still ingested *after* this boundary.
        if let Some(at) = self.last_drained {
            let next_tick = Duration::from_millis(at.as_millis().saturating_add(1));
            while let Some(left) = next_tick.checked_sub(self.start.elapsed()) {
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left);
            }
        }
        self.now()
    }

    fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, AdapterError> {
        let result = match session {
            Some(session) => self.client.call_session(session, method, params),
            None => self.client.call(method, params),
        };
        self.ingest_transport_events();
        match result {
            Ok(value) => Ok(value),
            Err(error) => Err(self.map_cdp_error(method, error)),
        }
    }

    fn call_input(
        &mut self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, AdapterError> {
        let result = self
            .client
            .call_session_with_timeout(session, method, params, INPUT_TIMEOUT);
        self.ingest_transport_events();
        match result {
            Ok(value) => Ok(value),
            Err(error) => Err(self.map_cdp_error(method, error)),
        }
    }

    fn map_cdp_error(&mut self, method: &str, error: CdpError) -> AdapterError {
        if let Some(mirror) = &mut self.mirror {
            mirror.invalidate();
        }
        match error {
            CdpError::Protocol { message, .. } => AdapterError::Protocol {
                method: method.to_owned(),
                message,
            },
            CdpError::Timeout { operation, .. } => AdapterError::Timeout { operation },
            CdpError::Disconnected(_) | CdpError::Io(_) | CdpError::WebSocket(_) => {
                self.disconnected_pending = true;
                AdapterError::Disconnected
            }
            CdpError::InvalidResponse(reason)
            | CdpError::Launch(reason)
            | CdpError::Http { reason, .. } => AdapterError::InvalidResponse {
                operation: method.to_owned(),
                reason,
            },
        }
    }

    fn refresh_targets(&mut self) -> Result<(), AdapterError> {
        let result = self.call(None, "Target.getTargets", json!({}))?;
        let infos = result
            .get("targetInfos")
            .and_then(Value::as_array)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Target.getTargets".to_owned(),
                reason: "result has no targetInfos array".to_owned(),
            })?;

        let previous = self
            .target_by_id
            .iter()
            .filter(|(_, state)| state.present)
            .map(|(target, state)| (*target, state.session.clone()))
            .collect::<Vec<_>>();
        for state in self.target_by_id.values_mut() {
            state.present = false;
        }
        self.oopif_frames = OopifInventory::from_infos(infos);

        for info in infos {
            let Some(cdp_id) = info.get("targetId").and_then(Value::as_str) else {
                continue;
            };
            let kind = match info.get("type").and_then(Value::as_str) {
                Some("page") => TargetKind::Page,
                Some("iframe") => TargetKind::Iframe,
                _ => continue,
            };
            let target = if let Some(target) = self.target_id_by_cdp.get(cdp_id) {
                *target
            } else {
                let target = TargetId::new(self.next_target);
                self.next_target = self.next_target.saturating_add(1);
                self.target_id_by_cdp.insert(cdp_id.to_owned(), target);
                target
            };
            let url = info
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let title = info
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let state = self
                .target_by_id
                .entry(target)
                .or_insert_with(|| TargetState {
                    cdp_id: cdp_id.to_owned(),
                    kind,
                    url: String::new(),
                    title: String::new(),
                    present: false,
                    session: None,
                    accessibility_enabled: false,
                });
            state.kind = kind;
            state.url = url;
            state.title = title;
            state.present = true;
        }

        let mut disappeared = Vec::new();
        for (target, session) in previous {
            if self
                .target_by_id
                .get(&target)
                .is_some_and(|state| !state.present)
            {
                if let Some(session) = session {
                    self.session_targets.remove(&session);
                    if let Some(state) = self.target_by_id.get_mut(&target) {
                        state.session = None;
                        state.accessibility_enabled = false;
                    }
                }
                disappeared.push(target);
            }
        }
        for target in disappeared {
            self.detach_target(target);
        }
        Ok(())
    }

    fn ensure_session(&mut self, target: TargetId) -> Result<String, AdapterError> {
        let (present, kind, session) = {
            let state = self
                .target_by_id
                .get(&target)
                .ok_or(AdapterError::TargetNotFound { target })?;
            (state.present, state.kind, state.session.clone())
        };
        if !present {
            return Err(AdapterError::TargetNotFound { target });
        }
        if kind != TargetKind::Page && self.owner_page(target).is_none() {
            return Err(AdapterError::UnsupportedCapability {
                capability: Capability::OopifRouting,
                reason: "unverified iframe owner".to_owned(),
            });
        }
        if let Some(session) = session {
            return Ok(session);
        }

        let cdp_id = self
            .target_by_id
            .get(&target)
            .map(|state| state.cdp_id.clone())
            .ok_or(AdapterError::TargetNotFound { target })?;
        let value = self.call(
            None,
            "Target.attachToTarget",
            json!({ "targetId": cdp_id, "flatten": true }),
        )?;
        let session = value
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Target.attachToTarget".to_owned(),
                reason: "result has no sessionId".to_owned(),
            })?
            .to_owned();

        if let Some(state) = self.target_by_id.get_mut(&target) {
            state.session = Some(session.clone());
        }
        self.session_targets.insert(session.clone(), target);

        if let Err(error) = self.call(Some(&session), "Page.enable", json!({})) {
            self.forget_session(&session);
            return Err(error);
        }
        if let Err(error) = self.call(Some(&session), "DOM.enable", json!({})) {
            self.forget_session(&session);
            return Err(error);
        }
        if let Err(error) = self.call(Some(&session), "Network.enable", json!({})) {
            self.forget_session(&session);
            return Err(error);
        }
        // Pin the viewport so geometry, hit-testing, and token counts are
        // comparable across attempts and machines.
        if kind == TargetKind::Page
            && let Err(error) = self.call(
                Some(&session),
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": crate::cdp::VIEWPORT_WIDTH,
                    "height": crate::cdp::VIEWPORT_HEIGHT,
                    "deviceScaleFactor": 1,
                    "mobile": false,
                }),
            )
        {
            self.forget_session(&session);
            return Err(error);
        }
        Ok(session)
    }

    fn forget_session(&mut self, session: &str) {
        if let Some(target) = self.session_targets.remove(session) {
            if let Some(state) = self.target_by_id.get_mut(&target) {
                if state.session.as_deref() == Some(session) {
                    state.session = None;
                    state.accessibility_enabled = false;
                }
            }
            self.pending_network.remove(&target);
            self.network_last_activity.remove(&target);
        }
    }

    fn create_isolated_world(&mut self, session: &str) -> Result<i64, AdapterError> {
        let tree = self.call(Some(session), "Page.getFrameTree", json!({}))?;
        let frame_id = tree
            .pointer("/frameTree/frame/id")
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Page.getFrameTree".to_owned(),
                reason: "frame tree has no main frame id".to_owned(),
            })?;
        self.isolated_frame_world(session, frame_id, "browser-state-eval")
    }

    fn isolated_frame_world(
        &mut self,
        session: &str,
        frame_id: &str,
        name: &str,
    ) -> Result<i64, AdapterError> {
        let world = self.call(
            Some(session),
            "Page.createIsolatedWorld",
            json!({
                "frameId": frame_id,
                "worldName": name,
                "grantUniveralAccess": false
            }),
        )?;
        world
            .get("executionContextId")
            .and_then(Value::as_i64)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Page.createIsolatedWorld".to_owned(),
                reason: "result has no executionContextId".to_owned(),
            })
    }

    fn enable_accessibility(
        &mut self,
        target: TargetId,
        session: &str,
    ) -> Result<bool, AdapterError> {
        if self
            .target_by_id
            .get(&target)
            .is_some_and(|state| state.accessibility_enabled)
        {
            return Ok(true);
        }
        self.call(Some(session), "Accessibility.enable", json!({}))?;
        if let Some(state) = self.target_by_id.get_mut(&target) {
            state.accessibility_enabled = true;
        }
        Ok(true)
    }

    fn intern_frame(&mut self, target: TargetId, cdp_frame_id: &str) -> FrameId {
        let key = (target, cdp_frame_id.to_owned());
        if let Some(frame) = self.frame_id_by_key.get(&key) {
            return *frame;
        }
        let frame = FrameId::new(self.next_frame);
        self.next_frame = self.next_frame.saturating_add(1);
        self.frame_id_by_key.insert(key, frame);
        self.frames.insert(
            frame,
            FrameState {
                target,
                parent: None,
                loader_id: None,
                url: String::new(),
                epoch: DocumentEpoch::new(1),
                presence: FramePresence::Attached,
            },
        );
        frame
    }

    /// Apply loader changes and detach absent frames. Detachment already
    /// invalidates the epoch, even if a later tree reuses the frame ID.
    fn sync_frame_tree(&mut self, target: TargetId, entries: &[FrameEntry]) {
        let mut seen = BTreeSet::new();
        for entry in entries {
            let parent = entry
                .parent_id
                .as_deref()
                .map(|parent| self.intern_frame(target, parent));
            let frame = self.intern_frame(target, &entry.cdp_id);
            seen.insert(frame);
            if let Some(state) = self.frames.get_mut(&frame) {
                let loader_changed = state.loader_id.as_deref() != Some(entry.loader_id.as_str());
                if state.loader_id.is_some() && loader_changed {
                    state.epoch = DocumentEpoch::new(state.epoch.get() + 1);
                }
                state.loader_id = Some(entry.loader_id.clone());
                state.url.clone_from(&entry.url);
                state.parent = parent;
                state.presence = FramePresence::Attached;
            }
            if parent.is_none() {
                self.main_frames.insert(target, frame);
            }
        }

        for (frame, state) in &mut self.frames {
            if state.target == target && !seen.contains(frame) {
                state.detach();
            }
        }
    }

    fn detach_target(&mut self, target: TargetId) {
        for state in self
            .frames
            .values_mut()
            .filter(|state| state.target == target)
        {
            state.detach();
        }
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target,
            frame: None,
            document_epoch: None,
            kind: AdapterEventKind::Detached,
        });
    }

    fn ingest_transport_events(&mut self) {
        let events = self.client.take_events();
        for event in events {
            self.handle_event(&event);
        }
    }

    fn event_target(&self, event: &CdpEvent) -> Option<TargetId> {
        if let Some(session) = event.session_id.as_deref() {
            if let Some(target) = self.session_targets.get(session) {
                return Some(*target);
            }
        }
        event
            .params
            .get("targetId")
            .and_then(Value::as_str)
            .and_then(|cdp_id| self.target_id_by_cdp.get(cdp_id).copied())
    }

    fn handle_event(&mut self, event: &CdpEvent) {
        if self.mirror.is_some() {
            let target = self.event_target(event);
            if let Some(mirror) = &mut self.mirror {
                mirror.observe(event, target);
            }
        }
        match event.method.as_str() {
            "Target.detachedFromTarget" | "Target.targetDestroyed" => {
                self.handle_detached_target(event);
            }
            "Target.targetCrashed" => {
                if let Some(target) = self.event_target(event) {
                    let at = self.now();
                    self.push_event(AdapterEvent {
                        at,
                        target,
                        frame: None,
                        document_epoch: None,
                        kind: AdapterEventKind::Disconnected,
                    });
                } else {
                    self.push_unrouted(AdapterEventKind::QueueOverflow);
                }
            }
            "Page.frameNavigated" => self.handle_frame_navigated(event),
            "Page.frameDetached" => self.handle_frame_detached(event),
            "Page.navigatedWithinDocument" => self.handle_navigated_within_document(event),
            "DOM.documentUpdated" => self.handle_document_updated(event),
            "DOM.childNodeInserted"
            | "DOM.childNodeRemoved"
            | "DOM.attributeModified"
            | "DOM.characterDataModified" => self.handle_dom_node_event(event),
            "Network.requestWillBeSent" => self.handle_network_request(event),
            "Network.loadingFinished" | "Network.loadingFailed" => {
                self.handle_network_finished(event);
            }
            "Accessibility.nodesUpdated" => {
                if let Some(target) = self.event_target(event) {
                    let at = self.now();
                    self.push_event(AdapterEvent {
                        at,
                        target,
                        frame: None,
                        document_epoch: None,
                        kind: AdapterEventKind::NodesUpdated,
                    });
                } else {
                    self.push_unrouted(AdapterEventKind::QueueOverflow);
                }
            }
            _ => {}
        }
    }

    fn handle_network_request(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            return;
        };
        // CDP repeats requestWillBeSent with the same id across redirect hops.
        if let Some(id) = event.params["requestId"].as_str() {
            self.pending_network
                .entry(target)
                .or_default()
                .insert(id.to_owned());
        }
        self.network_last_activity.insert(target, Instant::now());
    }

    fn handle_network_finished(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            return;
        };
        if let Some(pending) = self.pending_network.get_mut(&target)
            && let Some(id) = event.params["requestId"].as_str()
        {
            pending.remove(id);
        }
        self.network_last_activity.insert(target, Instant::now());
    }

    fn handle_detached_target(&mut self, event: &CdpEvent) {
        let target = self.event_target(event);
        let session = event.session_id.clone().or_else(|| {
            event
                .params
                .get("sessionId")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        });
        if let Some(session) = session {
            self.forget_session(&session);
        }
        if let Some(target) = target {
            self.detach_target(target);
        } else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
        }
    }

    fn handle_frame_navigated(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let Some(frame) = event.params.get("frame") else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let Some(cdp_id) = frame.get("id").and_then(Value::as_str) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let loader_id = frame
            .get("loaderId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let url = frame
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let parent = frame
            .get("parentId")
            .and_then(Value::as_str)
            .map(|parent| self.intern_frame(target, parent));
        let key = (target, cdp_id.to_owned());
        let made_new = !self.frame_id_by_key.contains_key(&key);
        let frame_id = self.intern_frame(target, cdp_id);
        let restored =
            event.params.get("type").and_then(Value::as_str) == Some("BackForwardCacheRestore");

        let Some(state) = self.frames.get_mut(&frame_id) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let loader_changed = state.loader_id.as_deref() != Some(loader_id.as_str());
        let url_changed = state.url != url;
        let epoch_changed = state.loader_id.is_some() && (loader_changed || restored);
        if epoch_changed {
            state.epoch = DocumentEpoch::new(state.epoch.get() + 1);
        }
        let was_detached = state.detached();
        state.loader_id = Some(loader_id);
        state.url = url;
        state.parent = parent;
        state.presence = FramePresence::Attached;

        if parent.is_none() {
            self.main_frames.insert(target, frame_id);
        }

        let kind = if made_new {
            AdapterEventKind::ChildDocumentAttached
        } else if epoch_changed || was_detached {
            AdapterEventKind::DocumentUpdated
        } else if url_changed {
            AdapterEventKind::NodesUpdated
        } else {
            return;
        };
        let document_epoch = Some(state.epoch);
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target,
            frame: Some(frame_id),
            document_epoch,
            kind,
        });
    }

    fn handle_frame_detached(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let Some(cdp_id) = event.params.get("frameId").and_then(Value::as_str) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let frame = self.intern_frame(target, cdp_id);
        if let Some(state) = self.frames.get_mut(&frame) {
            state.detach();
        }
        let document_epoch = self.frames.get(&frame).map(|state| state.epoch);
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target,
            frame: Some(frame),
            document_epoch,
            kind: AdapterEventKind::Detached,
        });
    }

    fn handle_navigated_within_document(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let Some(cdp_id) = event.params.get("frameId").and_then(Value::as_str) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let url = event
            .params
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let frame = self.intern_frame(target, cdp_id);
        if let Some(state) = self.frames.get_mut(&frame) {
            state.url = url;
        }
        let document_epoch = self.frames.get(&frame).map(|state| state.epoch);
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target,
            frame: Some(frame),
            document_epoch,
            kind: AdapterEventKind::NodesUpdated,
        });
    }

    fn handle_document_updated(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let main = self.main_frames.get(&target).copied();
        if let Some(frame) = main {
            if let Some(state) = self.frames.get_mut(&frame) {
                state.epoch = DocumentEpoch::new(state.epoch.get() + 1);
            }
        }
        let document_epoch =
            main.and_then(|frame| self.frames.get(&frame).map(|state| state.epoch));
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target,
            frame: main,
            document_epoch,
            kind: AdapterEventKind::DocumentUpdated,
        });
    }

    fn handle_dom_node_event(&mut self, event: &CdpEvent) {
        let Some(target) = self.event_target(event) else {
            self.push_unrouted(AdapterEventKind::QueueOverflow);
            return;
        };
        let frame = event
            .params
            .get("node")
            .or_else(|| event.params.get("parentNode"))
            .and_then(|node| node.get("frameId"))
            .and_then(Value::as_str)
            .and_then(|cdp_id| {
                self.frame_id_by_key
                    .get(&(target, cdp_id.to_owned()))
                    .copied()
            });
        let document_epoch =
            frame.and_then(|frame| self.frames.get(&frame).map(|state| state.epoch));
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target,
            frame,
            document_epoch,
            kind: AdapterEventKind::NodesUpdated,
        });
    }

    fn push_event(&mut self, event: AdapterEvent) {
        if let Some(mirror) = &mut self.mirror
            && (self.events.len() >= MAX_EVENT_QUEUE
                || event.kind != AdapterEventKind::NodesUpdated)
        {
            mirror.invalidate();
        }
        if self.events.len() >= MAX_EVENT_QUEUE {
            self.events.clear();
            let at = self.now();
            self.events.push_back(AdapterEvent {
                at,
                target: UNROUTED_TARGET,
                frame: None,
                document_epoch: None,
                kind: AdapterEventKind::QueueOverflow,
            });
        }
        self.events.push_back(event);
    }

    fn push_unrouted(&mut self, kind: AdapterEventKind) {
        if self
            .events
            .back()
            .is_some_and(|event| event.target == UNROUTED_TARGET && event.kind == kind)
        {
            return;
        }
        let at = self.now();
        self.push_event(AdapterEvent {
            at,
            target: UNROUTED_TARGET,
            frame: None,
            document_epoch: None,
            kind,
        });
    }

    fn capture_children(
        &mut self,
        targets: &[TargetId],
        request: &CaptureRequest,
        captured: &mut CaptureAccumulator,
    ) -> usize {
        let children = self
            .target_by_id
            .keys()
            .copied()
            .filter(|id| {
                self.owner_page(*id)
                    .is_some_and(|page| targets.contains(&page))
            })
            .collect::<Vec<_>>();
        let mut count = 0;
        for child in children {
            self.capture_target(child, request, captured);
            if captured.documents.iter().any(|d| d.target == child) {
                count += 1;
            }
        }
        count
    }

    fn capture_target(
        &mut self,
        target: TargetId,
        request: &CaptureRequest,
        captured: &mut CaptureAccumulator,
    ) {
        let Some((session, entries)) = self.capture_frames(target, captured) else {
            return;
        };
        self.capture_documents(target, &session, &entries, request, captured);
        if request.include_accessibility {
            self.capture_accessibility(target, &session, request, captured);
        }
    }

    fn capture_frames(
        &mut self,
        target: TargetId,
        captured: &mut CaptureAccumulator,
    ) -> Option<(String, Vec<FrameEntry>)> {
        let session = match self.ensure_session(target) {
            Ok(session) => session,
            Err(error) => {
                captured.issue(
                    CaptureIssueKind::UnsupportedData,
                    format!("target {target} could not be attached: {error}"),
                );
                return None;
            }
        };
        let frame_tree = match self.call(Some(&session), "Page.getFrameTree", json!({})) {
            Ok(value) => value,
            Err(error) => {
                captured.issue(
                    CaptureIssueKind::UnsupportedData,
                    format!("target {target} frame tree is unavailable: {error}"),
                );
                return None;
            }
        };
        let mut entries = match parse_frame_tree(&frame_tree) {
            Ok(entries) => entries,
            Err(reason) => {
                captured.issue(
                    CaptureIssueKind::UnsupportedData,
                    format!("target {target} frame tree is invalid: {reason}"),
                );
                return None;
            }
        };
        if let Some(page) = self.owner_page(target) {
            let root = entries.first_mut()?;
            if root.cdp_id != self.target_by_id[&target].cdp_id
                || root.parent_id.as_ref() != Some(&self.target_by_id[&page].cdp_id)
            {
                captured.issue(
                    CaptureIssueKind::UnsupportedFrame,
                    "iframe owner changed".into(),
                );
                return None;
            }
            root.parent_id = None;
        }
        self.sync_frame_tree(target, &entries);
        // Retain the tombstone for ref validation, not as a permanent gap
        // on every later document in this tab. Listing frames cannot consume it.
        for (frame, state) in &mut self.frames {
            if state.target != target || state.presence != FramePresence::PendingDetach {
                continue;
            }
            state.presence = FramePresence::ReportedDetach;
            captured.issue(
                CaptureIssueKind::FrameDetached,
                format!("frame {frame} in target {target} is detached and was not captured"),
            );
        }
        Some((session, entries))
    }

    fn capture_documents(
        &mut self,
        target: TargetId,
        session: &str,
        entries: &[FrameEntry],
        request: &CaptureRequest,
        captured: &mut CaptureAccumulator,
    ) {
        let frame_epochs = entries
            .iter()
            .filter_map(|entry| {
                let frame = self
                    .frame_id_by_key
                    .get(&(target, entry.cdp_id.clone()))
                    .copied()?;
                let epoch = self.frames.get(&frame)?.epoch;
                Some((frame, epoch))
            })
            .collect::<BTreeMap<_, _>>();

        let Some(parsed) = self.snapshot_documents(target, session, request, captured) else {
            return;
        };

        let mut snapshot_frames = BTreeSet::new();
        for document in parsed {
            let cdp_frame_id = document.cdp_frame_id.clone();
            let frame = self.intern_frame(target, &cdp_frame_id);
            // A historical frame ID is not a route in this inventory.
            if !frame_epochs.contains_key(&frame) {
                captured.issue(
                    CaptureIssueKind::UnsupportedFrame,
                    format!(
                        "document frame {cdp_frame_id} in target {target} was not in the frame tree; its route is unverified"
                    ),
                );
            }
            let epoch = frame_epochs.get(&frame).copied().unwrap_or_else(|| {
                self.frames
                    .get(&frame)
                    .map_or_else(|| DocumentEpoch::new(1), |state| state.epoch)
            });
            captured.captured_frames.insert((target, frame));
            captured.captured_epochs.insert((target, frame), epoch);
            snapshot_frames.insert(cdp_frame_id);
            captured.documents.push(DocumentCapture {
                target,
                frame,
                document_epoch: epoch,
                url: document.url,
                base_url: document.base_url,
                title: document.title,
                nodes: document.nodes,
            });
        }

        for entry in entries {
            if snapshot_frames.contains(&entry.cdp_id) {
                continue;
            }
            let reason = self.oopif_frames.parents.get_key_value(&entry.cdp_id).map_or_else(
                || {
                    format!(
                        "frame {} in target {target} produced no DOMSnapshot document; it may be detached or unsupported",
                        entry.cdp_id
                    )
                },
                |(oopif, _)| {
                    format!(
                        "frame {} belongs to out-of-process target {oopif}, which is not attached: {OOPIF_REASON}",
                        entry.cdp_id
                    )
                },
            );
            captured.issue(CaptureIssueKind::UnsupportedFrame, reason);
        }
    }

    fn snapshot_documents(
        &mut self,
        target: TargetId,
        session: &str,
        request: &CaptureRequest,
        captured: &mut CaptureAccumulator,
    ) -> Option<Vec<ParsedDocument>> {
        let snapshot = match self.call(
            Some(session),
            "DOMSnapshot.captureSnapshot",
            // layout.bounds is unconditional. includeDOMRects additionally
            // computes offset/client/scroll rects, none used by capture_layout.
            json!({"computedStyles": &request.computed_styles}),
        ) {
            Ok(value) => value,
            Err(error) => {
                captured.issue(
                    CaptureIssueKind::UnsupportedData,
                    format!("target {target} snapshot is unavailable: {error}"),
                );
                return None;
            }
        };
        match parse_snapshot(&snapshot, &request.computed_styles) {
            Ok(parsed) => Some(parsed),
            Err(reason) => {
                captured.issue(
                    CaptureIssueKind::UnsupportedData,
                    format!("target {target} snapshot could not be parsed: {reason}"),
                );
                None
            }
        }
    }

    fn capture_accessibility(
        &mut self,
        target: TargetId,
        session: &str,
        request: &CaptureRequest,
        captured: &mut CaptureAccumulator,
    ) {
        match self.enable_accessibility(target, session) {
            Ok(true) => {
                let params = request
                    .max_ax_depth
                    .map_or_else(|| json!({}), |depth| json!({ "depth": depth }));
                match self.call(Some(session), "Accessibility.getFullAXTree", params) {
                    Ok(value) => match parse_ax(&value, request.max_ax_depth) {
                        Ok(mut nodes) => {
                            let frame = self.main_frames.get(&target).copied();
                            for node in &mut nodes {
                                node.target = Some(target);
                                node.frame = frame;
                            }
                            let (nodes, dropped) = dedup_ax(nodes);
                            if dropped > 0 {
                                captured.issue(
                                    CaptureIssueKind::DuplicateAxNode,
                                    format!(
                                        "target {target} AX tree repeated {dropped} node ids; the first occurrence is kept"
                                    ),
                                );
                            }
                            captured.append_ax(target, nodes);
                        }
                        Err(reason) => captured.issue(
                            CaptureIssueKind::UnsupportedData,
                            format!("target {target} AX result could not be parsed: {reason}"),
                        ),
                    },
                    Err(error) => captured.issue(
                        CaptureIssueKind::UnsupportedData,
                        format!("target {target} AX tree is unavailable: {error}"),
                    ),
                }
            }
            Ok(false) => {}
            Err(error) => captured.issue(
                CaptureIssueKind::UnsupportedData,
                format!("target {target} accessibility could not be enabled: {error}"),
            ),
        }
    }
}

impl CdpAdapter {
    /// Resolves a backend node and checks that it is still connected.
    ///
    /// `DOM.resolveNode` also succeeds for a node removed from the document, so
    /// attachment is checked with a JavaScript property read on the resolved
    /// node. `None` means the node could not be resolved or its attached state
    /// was not readable.
    fn node_attached(&mut self, session: &str, backend: u64) -> Result<Option<bool>, AdapterError> {
        let resolution = match self.call(
            Some(session),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend }),
        ) {
            Ok(value) => value,
            Err(AdapterError::Protocol { message, .. }) if is_missing_node(&message) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let Some(object_id) = resolution
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(Value::as_str)
        else {
            return Ok(None);
        };
        let value = match self.call(
            Some(session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": "function() { return this.isConnected === true; }",
                "returnByValue": true,
                "silent": true,
            }),
        ) {
            Ok(value) => value,
            Err(AdapterError::Protocol { message, .. }) if is_missing_node(&message) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        Ok(value
            .get("result")
            .and_then(|result| result.get("value"))
            .and_then(Value::as_bool))
    }

    fn dispatch_click(
        &mut self,
        session: &str,
        x: f64,
        y: f64,
        button: MouseButton,
        count: u8,
    ) -> Result<(), AdapterError> {
        let (page_x, page_y) = self.viewport_offset(session)?;
        let x = x - page_x;
        let y = y - page_y;
        let (name, mask) = mouse_button(button);
        let click_count = i64::from(count);
        self.call_input(
            session,
            "Input.dispatchMouseEvent",
            json!({
                "type": "mousePressed",
                "x": x,
                "y": y,
                "button": name,
                "buttons": mask,
                "clickCount": click_count,
            }),
        )?;
        self.call_input(
            session,
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseReleased",
                "x": x,
                "y": y,
                "button": name,
                "buttons": 0,
                "clickCount": click_count,
            }),
        )?;
        Ok(())
    }

    fn dispatch_drag(
        &mut self,
        session: &str,
        from: (f64, f64),
        to: (f64, f64),
    ) -> Result<(), AdapterError> {
        let (x, y) = self.viewport_offset(session)?;
        let mut mouse = |kind: &str, fraction: f64, buttons: u8| {
            self.call_input(
                session,
                "Input.dispatchMouseEvent",
                json!({
                    "type":kind, "button":"left", "buttons":buttons, "clickCount":1,
                    "x":from.0-x+(to.0-from.0)*fraction,
                    "y":from.1-y+(to.1-from.1)*fraction,
                }),
            )
        };
        mouse("mousePressed", 0.0, 1)?;
        for step in 1..=12 {
            mouse("mouseMoved", f64::from(step) / 12.0, 1)?;
        }
        mouse("mouseReleased", 1.0, 0)?;
        Ok(())
    }

    fn dispatch_move(&mut self, session: &str, x: f64, y: f64) -> Result<(), AdapterError> {
        let (page_x, page_y) = self.viewport_offset(session)?;
        self.call_input(
            session,
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseMoved",
                "x": x - page_x,
                "y": y - page_y,
                "buttons": 0,
            }),
        )?;
        Ok(())
    }

    // bringToFront can return before focus has propagated to the owner.
    // Poll only the owner, never replay DOM.focus or keyboard input.
    fn wait_for_owner_focus(&mut self, page: &str) -> Result<(), AdapterError> {
        let context = self.create_isolated_world(page)?;
        let start = Instant::now();
        loop {
            let ready = self.call(
                Some(page),
                "Runtime.evaluate",
                json!({
                    "contextId": context,
                    "expression": "!document.hidden && document.hasFocus()",
                    "returnByValue": true
                }),
            )?;
            if ready["result"]["value"] == true {
                return Ok(());
            }
            if ready["result"]["value"] != false || start.elapsed() >= Duration::from_millis(100) {
                return Err(AdapterError::InvalidResponse {
                    operation: "keyboard focus".to_owned(),
                    reason: "owner page focus unavailable; no keyboard input was sent".to_owned(),
                });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn focus_for_input(&mut self, session: &str, backend: u64) -> Result<(), AdapterError> {
        // An inactive page can report activeElement before its focus handlers
        // have run. Input would activate it later and could redirect the input
        // after a seemingly successful node-only check.
        let target = *self
            .session_targets
            .get(session)
            .ok_or(AdapterError::Disconnected)?;
        let page = self.ensure_session(self.owner_page(target).unwrap_or(target))?;
        self.call(Some(&page), "Page.bringToFront", json!({}))?;
        if page != session {
            self.wait_for_owner_focus(&page)?;
        }
        self.call(
            Some(session),
            "DOM.focus",
            json!({ "backendNodeId": backend }),
        )?;
        let resolved = self.call(
            Some(session),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend }),
        )?;
        let object_id = resolved
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "keyboard focus".to_owned(),
                reason: "no objectId for the input target".to_owned(),
            })?;
        let result = self.call(
            Some(session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": "function() { return this.isConnected && this.ownerDocument.hasFocus() && this.getRootNode().activeElement === this; }",
                "returnByValue": true,
                "silent": true,
            }),
        );
        let _ = self.call(
            Some(session),
            "Runtime.releaseObject",
            json!({ "objectId": object_id }),
        );
        let result = result?;
        if result
            .get("result")
            .and_then(|value| value.get("value"))
            .and_then(Value::as_bool)
            != Some(true)
        {
            return Err(AdapterError::InvalidResponse {
                operation: "keyboard focus".to_owned(),
                reason: "target did not retain focus; no keyboard input was sent".to_owned(),
            });
        }
        Ok(())
    }

    fn dispatch_text(&mut self, session: &str, text: &str) -> Result<(), AdapterError> {
        self.call_input(session, "Input.insertText", json!({ "text": text }))?;
        Ok(())
    }

    fn dispatch_fill(
        &mut self,
        session: &str,
        backend: u64,
        text: &str,
    ) -> Result<(), AdapterError> {
        let resolved = self.call(
            Some(session),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend }),
        )?;
        let object_id = resolved
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "DOM.resolveNode".to_owned(),
                reason: "no objectId for the fill target".to_owned(),
            })?;
        self.call(
            Some(session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": "function() { if (typeof this.select === 'function') { this.select(); return true; } if (this.isContentEditable) { const range = document.createRange(); range.selectNodeContents(this); const selection = window.getSelection(); if (selection) { selection.removeAllRanges(); selection.addRange(range); } return true; } return false; }",
                "returnByValue": true,
                "silent": true,
            }),
        )?;
        self.call_input(session, "Input.insertText", json!({ "text": text }))?;
        Ok(())
    }

    fn option_sample(
        &mut self,
        session: &str,
        backend: u64,
        requested: &str,
        expected: Option<&str>,
    ) -> Result<Value, AdapterError> {
        let resolved = self.call(
            Some(session),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend }),
        )?;
        let object_id = resolved
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "DOM.resolveNode".to_owned(),
                reason: "no objectId for the select target".to_owned(),
            })?;
        let applied = self.call(
            Some(session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": r"function(requested, expected) {
                    if (!this.isConnected || this.tagName !== 'SELECT' || this.multiple ||
                        this.matches(':disabled')) return {invalid:true};
                    const options = [...this.options];
                    const matches = options.filter(o=>o.value===requested || o.label===requested);
                    if (matches.length>1) return {invalid:true};
                    const option = matches[0];
                    if (!option || option.matches(':disabled')) return {pending:true};
                    const value = option.value;
                    if (options.filter(o=>o.value===value).length!==1) return {invalid:true};
                    if (expected===null) return {value};
                    if (value!==expected) return {invalid:true};
                    this.value = value;
                    this.dispatchEvent(new Event('input', { bubbles: true }));
                    this.dispatchEvent(new Event('change', { bubbles: true }));
                    return {sent:true};
                }",
                "arguments": [{ "value": requested },{"value":expected}],
                "returnByValue": true,
                "silent": true,
            }),
        );
        let _ = self.call(
            Some(session),
            "Runtime.releaseObject",
            json!({"objectId":object_id}),
        );
        Ok(applied?["result"]["value"].take())
    }

    fn dispatch_key(
        &mut self,
        session: &str,
        key: &str,
        code: &str,
        modifiers: u32,
    ) -> Result<(), AdapterError> {
        for event_type in ["keyDown", "keyUp"] {
            let mut params = json!({
                "type": event_type,
                "key": key,
                "code": code,
                "modifiers": modifiers,
            });
            if let Some(virtual_key) = command_virtual_key(key) {
                params["windowsVirtualKeyCode"] = json!(virtual_key);
            }
            if event_type == "keyDown" && modifiers == 0 {
                match key {
                    "Enter" => params["text"] = json!("\r"),
                    " " => params["text"] = json!(" "),
                    _ => {}
                }
            }
            self.call_input(session, "Input.dispatchKeyEvent", params)?;
        }
        Ok(())
    }

    fn viewport_offset(&mut self, session: &str) -> Result<(f64, f64), AdapterError> {
        let metrics = self.call(Some(session), "Page.getLayoutMetrics", json!({}))?;
        let viewport = metrics.get("cssVisualViewport");
        let x = viewport
            .and_then(|value| value.get("pageX"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let y = viewport
            .and_then(|value| value.get("pageY"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        Ok((x, y))
    }

    fn dispatch_scroll(
        &mut self,
        session: &str,
        delta_x: f64,
        delta_y: f64,
    ) -> Result<(), AdapterError> {
        let metrics = self.call(Some(session), "Page.getLayoutMetrics", json!({}))?;
        let viewport = metrics.get("cssLayoutViewport");
        let x = viewport
            .and_then(|value| value.get("clientWidth"))
            .and_then(Value::as_f64)
            .map_or(0.0, |width| width / 2.0);
        let y = viewport
            .and_then(|value| value.get("clientHeight"))
            .and_then(Value::as_f64)
            .map_or(0.0, |height| height / 2.0);
        self.call_input(
            session,
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseWheel",
                "x": x,
                "y": y,
                "deltaX": delta_x,
                "deltaY": delta_y,
            }),
        )?;
        Ok(())
    }

    fn read_material(
        &mut self,
        session: &str,
        backend: u64,
    ) -> Result<ValidatedMaterial, AdapterError> {
        let mut material = ValidatedMaterial::default();
        let mut ax_role = None;
        if let Ok(value) = self.call(
            Some(session),
            "Accessibility.getPartialAXTree",
            json!({ "backendNodeId": backend, "fetchRelatives": false }),
        ) && let Some(node) = value
            .get("nodes")
            .and_then(Value::as_array)
            .and_then(|nodes| nodes.first())
        {
            ax_role = ax_value(node, "role");
        }

        let resolution = match self.call(
            Some(session),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend }),
        ) {
            Ok(value) => value,
            Err(AdapterError::Protocol { message, .. }) if is_missing_node(&message) => {
                return Ok(material);
            }
            Err(error) => return Err(error),
        };
        let Some(object_id) = resolution
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(Value::as_str)
        else {
            return Ok(material);
        };
        let value = match self.call(
            Some(session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": MATERIAL_FUNCTION,
                "returnByValue": true,
                "silent": true,
            }),
        ) {
            Ok(value) => value,
            Err(AdapterError::Protocol { message, .. }) if is_missing_node(&message) => {
                return Ok(material);
            }
            Err(error) => return Err(error),
        };
        let Some(current) = value.get("result").and_then(|result| result.get("value")) else {
            return Ok(material);
        };
        material.role = current
            .get("tag")
            .and_then(Value::as_str)
            .map(|tag| {
                state_core::projection::role_from_parts_with_type(
                    tag,
                    current.get("roleAttribute").and_then(Value::as_str),
                    current.get("type").and_then(Value::as_str),
                )
            })
            .or(ax_role);
        material.name =
            state_core::projection::computed_name_from_candidates(&material_candidates(current))
                .map(|(name, _)| name);
        material.field = string_field(current, "field");
        material.href = string_field(current, "href");
        material.base_url = string_field(current, "baseURL");
        material.value = string_field(current, "value");
        material.disabled = current.get("disabled").and_then(Value::as_bool);
        Ok(material)
    }
}

// No scrolling or input here: the executor owns preparation and retries.
// Nested-frame points are not silently treated as top-level coordinates.
const CLICK_POINT_FUNCTION: &str = r#"function(click) {
  if (!this.isConnected) return {reason: "target is detached"};
  function project(x,y) {
    let w = window;
    while (w !== w.top) {
      const owner = w.frameElement;
      if (!owner) return {x:x+w.scrollX, y:y+w.scrollY, remote:true};
      w = w.parent;
      for (let n=owner; n; n=n.parentElement || n.getRootNode().host) {
        const s=w.getComputedStyle(n);
        if (s.transform!=='none'||s.rotate!=='none'||s.scale!=='none'||Number(s.zoom)!==1)
          return {reason:'unsupported frame transform'};
      }
      const r=owner.getBoundingClientRect(), s=w.getComputedStyle(owner);
      x+=r.left+owner.clientLeft+parseFloat(s.paddingLeft);
      y+=r.top+owner.clientTop+parseFloat(s.paddingTop);
      if (owner.getRootNode().elementFromPoint(x,y)!==owner)
        return {reason:'frame owner covered or clipped'};
    }
    return {x:x+w.scrollX,y:y+w.scrollY};
  }
  // Background pages can expose stable coordinates before queued scroll
  // handlers get a rendering opportunity. Do not send input on that basis.
  if (document.hidden) return {hiddenDocument: true};
  const style = getComputedStyle(this);
  if (style.display === "none" || style.visibility === "hidden" || style.visibility === "collapse")
    return {reason: "target is hidden"};
  if (style.pointerEvents === "none") return {reason: "target does not receive pointer events"};
  const viewport = window.visualViewport;
  const left = viewport ? viewport.offsetLeft : 0;
  const top = viewport ? viewport.offsetTop : 0;
  const right = Math.min(document.documentElement.clientWidth, viewport ? left + viewport.width : innerWidth);
  const bottom = Math.min(innerHeight, viewport ? top + viewport.height : innerHeight);
  let best = null, bestArea = 0;
  for (const rect of this.getClientRects()) {
    const x1 = Math.max(left, rect.left), y1 = Math.max(top, rect.top);
    const x2 = Math.min(right, rect.right), y2 = Math.min(bottom, rect.bottom);
    if (x2 - x1 < 1 || y2 - y1 < 1) continue;
    const area = (x2 - x1) * (y2 - y1);
    if (area > bestArea) {
      bestArea = area;
      best = {x1, y1, x2, y2};
    }
  }
  if (!best) return {reason: "target has no positive visible client rectangle"};
  const root = this.getRootNode();
  const control = 'button,input,textarea,select,a[href],summary,[role=button i],[role=link i],[role=checkbox i],[role=radio i],[role=option i],[role=tab i],[role=menuitem i],[role=switch i],[role=combobox i]';
  let nested = false;
  let fallback;
  for (const [fx, fy] of [[.5,.5], [.25,.25], [.75,.25], [.25,.75], [.75,.75]]) {
    const x = best.x1 + (best.x2 - best.x1) * fx;
    const y = best.y1 + (best.y2 - best.y1) * fy;
    const hit = root.elementFromPoint(x, y);
    if (hit === this) return project(x,y);
    if (!hit || !this.contains(hit)) continue;
    if (!click) return project(x,y);
    let node = hit;
    while (node && node !== this) {
      if (node.matches(control) || node.onclick ||
          (node.matches('li') && node.parentElement === this && this.matches('ul,ol'))) break;
      node = node.parentElement;
    }
    if (node === this) fallback ??= {x,y};
    else nested = true;
  }
  if (fallback) return project(fallback.x,fallback.y);
  if (nested) return {reason: "nested control intercepts click; choose its own action or a child_label"};
  // Keep the blocked center for the independent CDP hit test and diagnostic.
  return project((best.x1 + best.x2) / 2, (best.y1 + best.y2) / 2);
}"#;

/// The DOM facts read at dispatch time.
///
/// The name cascade mirrors the projection's `computed_name` so a node is not
/// reported as changed only because the accessible name came from a different
/// source. Whitespace is normalized the same way.
const MATERIAL_FUNCTION: &str = r#"function() {
  const textOf = (node) => {
    if (!node) return "";
    const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    const parts = [];
    while (walker.nextNode()) {
      const value = (walker.currentNode.nodeValue || "").split(/\s+/).filter(Boolean).join(" ");
      if (value) parts.push(value);
    }
    return parts.join(" ");
  };
  const el = this;
  const tag = (el.tagName || "").toLowerCase();
  const type = (el.getAttribute("type") || "").toLowerCase();
  const labelledby = el.getAttribute("aria-labelledby");
  const labelledbyText = labelledby
    ? (labelledby.split(/\s+/).map((id) => textOf(document.getElementById(id))).filter(Boolean).join(" ") || null)
    : null;
  const labelForText = el.id
    ? (textOf(document.querySelector(`label[for="${CSS.escape(el.id)}"]`)) || null)
    : null;
  const ancestorLabelText = textOf(el.closest("label")) || null;
  const isField = tag === "input" || tag === "textarea" || tag === "select";
  const labelOf = (node) => {
    if (!node) return null;
    if (node.tagName === "LABEL" && !node.hasAttribute("for")) {
      return textOf(node) || null;
    }
    const label = node.querySelector("label:not([for])");
    return label ? (textOf(label) || null) : null;
  };
  let previousLabelText = null;
  if (isField) {
    if (el.previousElementSibling) {
      previousLabelText = labelOf(el.previousElementSibling);
    }
    if (previousLabelText === null && el.parentElement && el.parentElement.previousElementSibling) {
      previousLabelText = labelOf(el.parentElement.previousElementSibling);
    }
  }
  const isSubmit = tag === "input" && ["submit", "button", "reset", "image"].includes(type);
  return {
    tag,
    roleAttribute: el.getAttribute("role"),
    href: el.getAttribute("href"),
    baseURL: tag === "a" || tag === "area" ? el.ownerDocument.baseURI : null,
    type,
    ariaLabel: el.getAttribute("aria-label"),
    labelledbyText,
    labelForText,
    ancestorLabelText,
    previousLabelText,
    submitValue: isSubmit ? (el.getAttribute("value") || null) : null,
    placeholder: el.getAttribute("placeholder"),
    subtreeText: textOf(el) || null,
    field: el.getAttribute("name") || el.id || null,
    value: el.value != null ? String(el.value) : el.getAttribute("value"),
    disabled: el.disabled === true || el.getAttribute("aria-disabled") === "true"
  };
}"#;

fn material_candidates(value: &Value) -> state_core::projection::MaterialCandidates {
    state_core::projection::MaterialCandidates {
        tag: value
            .get("tag")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        input_type: string_field(value, "type"),
        aria_label: string_field(value, "ariaLabel"),
        labelledby_text: string_field(value, "labelledbyText"),
        label_for_text: string_field(value, "labelForText"),
        ancestor_label_text: string_field(value, "ancestorLabelText"),
        previous_label_text: string_field(value, "previousLabelText"),
        submit_value: string_field(value, "submitValue"),
        placeholder: string_field(value, "placeholder"),
        subtree_text: string_field(value, "subtreeText"),
    }
}

fn capture_page_targets(
    targets: &BTreeMap<TargetId, TargetState>,
    request: &CaptureRequest,
) -> Vec<TargetId> {
    let requested = request.targets.as_deref();
    targets
        .iter()
        .filter(|(target, state)| {
            state.present
                && state.kind == TargetKind::Page
                && requested.is_none_or(|requested| requested.contains(target))
        })
        .map(|(target, _)| *target)
        .collect()
}

fn capture_evidence(
    request: &CaptureRequest,
    scopes: &[ScopeId],
    coverage: Coverage,
    partial: bool,
    snapshot: &CaptureAccumulator,
) -> BTreeMap<ScopeId, ScopeEvidence> {
    // Duplicate AX ids do not truncate the separately captured DOM/layout
    // tables. Keep aggregate coverage partial; never upgrade scoped captures.
    let dom_layout = if !partial
        && request.include_accessibility
        && coverage == Coverage::Partial
        && !snapshot.issues.is_empty()
        && snapshot
            .issues
            .iter()
            .all(|i| i.kind == CaptureIssueKind::DuplicateAxNode)
    {
        Coverage::CompleteInScope
    } else {
        coverage
    };
    let mut requested = vec![DataKind::Dom];
    if request.include_accessibility {
        requested.push(DataKind::Accessibility);
    }
    if request.include_layout {
        requested.push(DataKind::Layout);
    }
    let mut captured = BTreeMap::new();
    captured.insert(DataKind::Dom, dom_layout);
    if request.include_accessibility {
        captured.insert(
            DataKind::Accessibility,
            if coverage.is_complete() && !snapshot.ax_nodes.is_empty() {
                Coverage::CompleteInScope
            } else {
                Coverage::Partial
            },
        );
    }
    if request.include_layout {
        captured.insert(
            DataKind::Layout,
            if dom_layout.is_complete() {
                Coverage::CompleteInScope
            } else {
                Coverage::Partial
            },
        );
    }
    scopes
        .iter()
        .cloned()
        .map(|scope| {
            (
                scope,
                ScopeEvidence::new(requested.iter().copied(), captured.clone()),
            )
        })
        .collect()
}

impl BrowserAdapter for CdpAdapter {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn targets(&mut self) -> Result<Vec<TargetInfo>, AdapterError> {
        self.refresh_targets()?;
        Ok(self
            .target_by_id
            .iter()
            .filter(|(_, state)| state.present)
            .map(|(target, state)| TargetInfo {
                target: *target,
                kind: state.kind,
                url: state.url.clone(),
                title: state.title.clone(),
            })
            .collect())
    }

    fn owns_browser(&self) -> bool {
        self.process.is_some()
    }

    fn open_target(&mut self, url: &str) -> Result<TargetId, AdapterError> {
        let value = self.call(None, "Target.createTarget", json!({ "url": url }))?;
        let cdp_id = value
            .get("targetId")
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Target.createTarget".to_owned(),
                reason: "result has no targetId".to_owned(),
            })?
            .to_owned();
        self.refresh_targets()?;
        self.target_id_by_cdp
            .get(&cdp_id)
            .copied()
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Target.createTarget".to_owned(),
                reason: format!("created target {cdp_id} is not in Target.getTargets"),
            })
    }

    fn target_key(&self, target: TargetId) -> Option<String> {
        self.target_by_id
            .get(&target)
            .map(|state| state.cdp_id.clone())
    }

    fn activate_target(&mut self, target: TargetId) -> Result<(), AdapterError> {
        let id = self
            .target_key(target)
            .ok_or(AdapterError::TargetNotFound { target })?;
        self.call(None, "Target.activateTarget", json!({ "targetId": id }))?;
        Ok(())
    }

    fn close_target(&mut self, target: TargetId) -> Result<(), AdapterError> {
        let cdp_id = self
            .target_by_id
            .get(&target)
            .map(|state| state.cdp_id.clone())
            .ok_or(AdapterError::TargetNotFound { target })?;
        self.call(None, "Target.closeTarget", json!({ "targetId": cdp_id }))?;
        // Headless Chromium can list the target for a moment after close.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.refresh_targets()?;
            let present = self
                .target_by_id
                .get(&target)
                .is_some_and(|state| state.present);
            if !present || Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn frames(&mut self, target: TargetId) -> Result<Vec<FrameInfo>, AdapterError> {
        self.refresh_targets()?;
        let kind = self
            .target_by_id
            .get(&target)
            .ok_or(AdapterError::TargetNotFound { target })?
            .kind;
        if kind != TargetKind::Page {
            return Err(AdapterError::UnsupportedCapability {
                capability: Capability::Frames,
                reason:
                    "frame enumeration requires a page target; child sessions are capture routes"
                        .to_owned(),
            });
        }
        let session = self.ensure_session(target)?;
        let value = self.call(Some(&session), "Page.getFrameTree", json!({}))?;
        let entries = parse_frame_tree(&value).map_err(|reason| AdapterError::InvalidResponse {
            operation: "Page.getFrameTree".to_owned(),
            reason,
        })?;
        self.sync_frame_tree(target, &entries);

        let mut infos = Vec::new();
        for entry in &entries {
            let Some(frame) = self
                .frame_id_by_key
                .get(&(target, entry.cdp_id.clone()))
                .copied()
            else {
                continue;
            };
            let Some(state) = self.frames.get(&frame) else {
                continue;
            };
            let support = if state.detached() {
                Support::Unsupported("frame is detached".to_owned())
            } else if self.oopif_frames.parents.contains_key(&entry.cdp_id) {
                Support::Unsupported(OOPIF_REASON.to_owned())
            } else if self.captured_frames.contains(&(target, frame)) || state.parent.is_none() {
                Support::Supported
            } else {
                Support::Partial(
                    "frame is enumerated but its document has not been captured yet".to_owned(),
                )
            };
            infos.push(FrameInfo {
                target,
                frame,
                parent: state.parent,
                url: state.url.clone(),
                document_epoch: state.epoch,
                support,
            });
        }
        Ok(infos)
    }

    fn capture(&mut self, request: &CaptureRequest) -> Result<PageCapture, AdapterError> {
        let captured_from = self.capture_start();
        self.ingest_transport_events();
        self.refresh_targets()?;

        let targets = capture_page_targets(&self.target_by_id, request);
        let mut oopifs = self.oopif_frames.relevant(
            &targets
                .iter()
                .map(|id| self.target_by_id[id].cdp_id.as_str())
                .collect(),
        );

        let mut captured = CaptureAccumulator::default();
        let partial = self.try_scoped(&targets, request, &mut captured);
        if targets.is_empty() {
            captured.missing_targets(request);
        } else if !partial {
            for &target in &targets {
                self.capture_target(target, request, &mut captured);
            }
            oopifs = oopifs.saturating_sub(self.capture_children(&targets, request, &mut captured));
        }

        if oopifs > 0
            && !captured
                .issues
                .iter()
                .any(|issue| issue.reason.contains("out-of-process"))
        {
            captured.issue(
                CaptureIssueKind::UnsupportedFrame,
                format!(
                    "{oopifs} out-of-process iframe target(s) are enumerated but not attached: {OOPIF_REASON}"
                ),
            );
        }

        self.ingest_transport_events();
        let drifted = captured
            .captured_epochs
            .iter()
            .filter(|((_, frame), epoch)| {
                self.frames
                    .get(frame)
                    .map(|state| state.epoch)
                    .is_none_or(|current| current != **epoch)
            })
            .map(|((target, frame), _)| (*target, *frame))
            .collect::<Vec<_>>();
        for (target, frame) in drifted {
            captured.issue(
                CaptureIssueKind::UnsupportedData,
                format!(
                    "frame {frame} in target {target} changed document during capture; recapture that scope"
                ),
            );
        }

        let missing_parents = captured.link_accessibility();
        if missing_parents > 0 {
            captured.issue(
                CaptureIssueKind::AxParentMissing,
                format!("{missing_parents} AX nodes reference parents outside the captured forest"),
            );
        }

        self.captured_frames = std::mem::take(&mut captured.captured_frames);

        let coverage = if captured.documents.is_empty() {
            Coverage::Unsupported
        } else if captured.issues.is_empty() {
            Coverage::CompleteInScope
        } else {
            Coverage::Partial
        };
        if let Some(mirror) = &mut self.mirror
            && !partial
            && coverage.is_complete()
        {
            mirror.seed(&captured.documents, &captured.ax_nodes);
        }
        let scopes = if request.scopes.is_empty() {
            vec![ScopeId::from("page")]
        } else {
            request.scopes.clone()
        };
        let captured_to = self.now();

        let evidence = capture_evidence(request, &scopes, coverage, partial, &captured);
        Ok(PageCapture {
            connection_epoch: self.connection_epoch,
            captured_from,
            captured_to,
            consistency: Consistency::BestEffort,
            documents: captured.documents,
            ax_nodes: captured.ax_nodes,
            scopes: scopes.into_iter().map(|scope| (scope, coverage)).collect(),
            evidence,
            issues: captured.issues,
        })
    }

    fn drain_events(&mut self) -> Vec<AdapterEvent> {
        self.ingest_transport_events();
        if self.disconnected_pending {
            self.disconnected_pending = false;
            let at = self.now();
            self.push_event(AdapterEvent {
                at,
                target: UNROUTED_TARGET,
                frame: None,
                document_epoch: None,
                kind: AdapterEventKind::Disconnected,
            });
        }
        if let Some(last) = self.events.back() {
            self.last_drained = Some(last.at);
        }
        self.events.drain(..).collect()
    }

    fn validate(
        &mut self,
        node_ref: NodeRef,
        hit_point: Option<(f64, f64)>,
    ) -> Result<TargetValidation, AdapterError> {
        let checked_at = self.now();
        let target = node_ref.target();
        let state = self
            .target_by_id
            .get(&target)
            .ok_or(AdapterError::TargetNotFound { target })?;
        if !state.present {
            return Err(AdapterError::TargetNotFound { target });
        }

        let route_matches = self.frames.get(&node_ref.frame()).is_some_and(|frame| {
            frame.target == target && !frame.detached() && frame.epoch == node_ref.document_epoch()
        });
        if !route_matches {
            return Ok(TargetValidation {
                material: ValidatedMaterial::default(),
                exists: false,
                route_matches: false,
                attached: false,
                hit: None,
                checked_at,
            });
        }

        let session = self.ensure_session(target)?;
        let attached = self.node_attached(&session, node_ref.backend_node_id())?;
        if attached != Some(true) {
            return Ok(TargetValidation {
                material: ValidatedMaterial::default(),
                exists: false,
                route_matches: true,
                attached: false,
                hit: None,
                checked_at,
            });
        }

        let hit = if let Some((x, y)) = hit_point {
            let (x, y) = self.local_hit(node_ref, x, y)?;
            // DOM.getNodeForLocation takes document coordinates. Mouse input
            // takes viewport coordinates, so only dispatch subtracts the
            // scroll offset.
            match self.call(
                Some(&session),
                "DOM.getNodeForLocation",
                json!({
                    "x": coordinate(x),
                    "y": coordinate(y),
                }),
            ) {
                Ok(value) => value
                    .get("backendNodeId")
                    .and_then(Value::as_u64)
                    // Never give a foreign frame's hit the requested route.
                    .filter(|_| {
                        value["frameId"].as_str().is_some_and(|id| {
                            self.frame_id_by_key.get(&(target, id.to_owned()))
                                == Some(&node_ref.frame())
                        })
                    })
                    .map(|backend| {
                        NodeRef::new(
                            node_ref.target(),
                            node_ref.frame(),
                            node_ref.document_epoch(),
                            backend,
                        )
                    }),
                Err(AdapterError::Protocol { message, .. }) if is_missing_node(&message) => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };

        let material = self.read_material(&session, node_ref.backend_node_id())?;
        Ok(TargetValidation {
            material,
            exists: true,
            route_matches: self.frames.get(&node_ref.frame()).is_some_and(|frame| {
                frame.target == target
                    && !frame.detached()
                    && frame.epoch == node_ref.document_epoch()
            }),
            attached: true,
            hit,
            checked_at,
        })
    }

    fn validate_child(
        &mut self,
        address: &state_core::projection::ChildAddress,
    ) -> Result<bool, AdapterError> {
        self.check_child(address)
    }

    fn validate_option_scope(
        &mut self,
        scope: &state_core::option_scope::OptionScope,
        option: NodeRef,
    ) -> Result<bool, AdapterError> {
        self.check_option_relation(scope, option)
    }

    fn wait_document_text(
        &mut self,
        root: NodeRef,
        text: &str,
        disappears: bool,
        timeout_ms: u64,
    ) -> Result<Option<WaitOutcome>, AdapterError> {
        self.poll_document(root, text, disappears, timeout_ms)
    }

    fn scroll_into_view(&mut self, node_ref: NodeRef) -> Result<(), AdapterError> {
        self.capabilities.require(Capability::PointerInput)?;
        let session = self.ensure_session(node_ref.target())?;
        self.call(
            Some(&session),
            "DOM.scrollIntoViewIfNeeded",
            json!({ "backendNodeId": node_ref.backend_node_id() }),
        )?;
        Ok(())
    }

    fn prepare_pointer(&mut self, node_ref: NodeRef) -> Result<(), AdapterError> {
        self.scroll_into_view(node_ref)?;
        // A newly activated tab can expose the new offset before processing
        // scroll events. A timer alone is not a rendering opportunity.
        let session = self.ensure_session(node_ref.target())?;
        let context = self.create_isolated_world(&session)?;
        let result = self.call(
            Some(&session),
            "Runtime.evaluate",
            json!({
                "contextId": context,
                "expression": r"new Promise(resolve => {
                    if (document.hidden) return resolve(false);
                    const timer = setTimeout(() => {
                        cancelAnimationFrame(frame);
                        resolve(false);
                    }, 500);
                    const frame = requestAnimationFrame(() => {
                        clearTimeout(timer);
                        resolve(!document.hidden);
                    });
                })",
                "awaitPromise": true,
                "returnByValue": true,
                "timeout": 1000
            }),
        )?;
        if result.pointer("/result/value").and_then(Value::as_bool) != Some(true) {
            return Err(AdapterError::Timeout {
                operation: "waiting for a visible frame after pointer scroll; check tab and window visibility".to_owned(),
            });
        }
        Ok(())
    }

    fn requires_edit_hit(&self) -> bool {
        true
    }

    fn wait_option(
        &mut self,
        node: NodeRef,
        requested: &str,
    ) -> Result<Option<String>, AdapterError> {
        let deadline = Instant::now() + Duration::from_secs(1);
        let session = self.ensure_session(node.target())?;
        while Instant::now() < deadline
            && self.frames.get(&node.frame()).is_some_and(|f| {
                !f.detached() && f.target == node.target() && f.epoch == node.document_epoch()
            })
        {
            let sample = self.option_sample(&session, node.backend_node_id(), requested, None)?;
            if Instant::now() >= deadline {
                break;
            }
            if sample["pending"] != true {
                return Ok(string_field(&sample, "value"));
            }
            thread::sleep(
                Duration::from_millis(50).min(deadline.saturating_duration_since(Instant::now())),
            );
        }
        Ok(None)
    }

    fn wait_control_motion(&mut self, target: TargetId) {
        // A popup can already expose its options while an ancestor is scaled
        // to zero. Sample once; never follow later animations or poll the page.
        const MOTION: &str = r"(async () => {
          if (document.hidden) return;
          // Frameworks can commit the initial and final styles on consecutive frames.
          await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
          if (document.hidden) return;
          const controls = 'button,input,select,textarea,a[href],li,[role=option],[role=button],[role=menuitem]';
          const pending = document.getAnimations().filter(a => {
            if (a.playState !== 'running' || !a.effect) return false;
            const end = a.effect.getComputedTiming().endTime;
            if (!(end > 0 && end <= 500) || a.playbackRate <= 0) return false;
            if (!a.effect.getKeyframes().some(k => k.transform || k.scale || k.translate)) return false;
            const node = a.effect.target;
            return node && (node.matches(controls) || node.querySelector(controls));
          });
          if (pending.length) return Promise.allSettled(pending.map(a => a.finished)).then(() => true);
        })()";
        let _ = self.evaluate(target, MOTION, EvalWorld::Isolated, 500);
    }

    fn live_click_point(&mut self, node_ref: NodeRef) -> Result<LiveClickPoint, AdapterError> {
        self.pointer_point(node_ref, true)
    }

    fn pointer_point(
        &mut self,
        node_ref: NodeRef,
        click: bool,
    ) -> Result<LiveClickPoint, AdapterError> {
        self.capabilities.require(Capability::HitTest)?;
        let session = self.ensure_session(node_ref.target())?;
        let resolved = match self.call(
            Some(&session),
            "DOM.resolveNode",
            json!({ "backendNodeId": node_ref.backend_node_id() }),
        ) {
            Ok(value) => value,
            Err(AdapterError::Protocol { message, .. }) if is_missing_node(&message) => {
                return Ok(LiveClickPoint::NotReady {
                    reason: "target no longer resolves".to_owned(),
                });
            }
            Err(error) => return Err(error),
        };
        let Some(object_id) = resolved
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(Value::as_str)
        else {
            return Ok(LiveClickPoint::NotReady {
                reason: "target has no live object".to_owned(),
            });
        };
        let value = self.call(
            Some(&session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": CLICK_POINT_FUNCTION,
                "arguments": [{"value":click}],
                "returnByValue": true,
                "silent": true,
            }),
        );
        let _ = self.call(
            Some(&session),
            "Runtime.releaseObject",
            json!({ "objectId": object_id }),
        );
        let value = value?;
        let Some(point) = value.get("result").and_then(|result| result.get("value")) else {
            return Ok(LiveClickPoint::NotReady {
                reason: "live geometry could not be read".to_owned(),
            });
        };
        if point.get("hiddenDocument") == Some(&Value::Bool(true)) {
            return Ok(LiveClickPoint::HiddenDocument);
        }
        if let Some(reason) = point.get("reason").and_then(Value::as_str) {
            return Ok(LiveClickPoint::NotReady {
                reason: reason.to_owned(),
            });
        }
        let x = point.get("x").and_then(Value::as_f64);
        let y = point.get("y").and_then(Value::as_f64);
        Ok(
            match x.zip(y).filter(|(x, y)| x.is_finite() && y.is_finite()) {
                Some((x, y)) if point["remote"] == true => {
                    let (dx, dy, _, _) = self.owner_offset(node_ref)?;
                    LiveClickPoint::Ready {
                        x: x + dx,
                        y: y + dy,
                    }
                }
                Some((x, y)) if self.owner_page(node_ref.target()).is_none() => {
                    LiveClickPoint::Ready { x, y }
                }
                _ => LiveClickPoint::NotReady {
                    reason: "live geometry has no finite point".to_owned(),
                },
            },
        )
    }

    fn screenshot(&mut self, target: TargetId) -> Result<String, AdapterError> {
        let session = self.ensure_session(target)?;
        let image = self.call(
            Some(&session),
            "Page.captureScreenshot",
            json!({
                "format":"png","fromSurface":true,"captureBeyondViewport":false
            }),
        )?;
        image["data"]
            .as_str()
            .filter(|s| s.starts_with("iVBOR") && s.len() <= 12 * 1024 * 1024)
            .map(str::to_owned)
            .ok_or_else(|| AdapterError::InvalidResponse {
                operation: "Page.captureScreenshot".into(),
                reason: "missing or oversized PNG".into(),
            })
    }

    fn dispatch(&mut self, request: &DispatchRequest) -> Result<DispatchReceipt, AdapterError> {
        if let Some(mirror) = &mut self.mirror {
            mirror.begin(request);
        }
        let capability = match request.input {
            Input::Upload(_) => Capability::Upload,
            Input::Drag { .. } => Capability::PointerInput,
            Input::Text(_) | Input::Fill(_) | Input::Select { .. } | Input::Key { .. } => {
                Capability::KeyboardInput
            }
            Input::Click { .. } | Input::Move { .. } | Input::Scroll { .. } => {
                Capability::PointerInput
            }
        };
        self.capabilities.require(capability)?;
        let target = request.node_ref.target();
        let route = if matches!(
            request.input,
            Input::Click { .. } | Input::Move { .. } | Input::Drag { .. }
        ) {
            self.owner_page(target).unwrap_or(target)
        } else {
            target
        };
        let session = self.ensure_session(route)?;
        let backend = request.node_ref.backend_node_id();
        if matches!(
            request.input,
            Input::Text(_) | Input::Fill(_) | Input::Key { .. }
        ) {
            self.focus_for_input(&session, backend)?;
        }

        match &request.input {
            Input::Drag { from, to } => self.dispatch_drag(&session, *from, *to)?,
            Input::Upload(path) => {
                self.call_input(
                    &session,
                    "DOM.setFileInputFiles",
                    json!({
                        "backendNodeId":backend, "files":[path]
                    }),
                )?;
            }
            Input::Click {
                x,
                y,
                button,
                count,
            } => self.dispatch_click(&session, *x, *y, *button, *count)?,
            Input::Move { x, y } => self.dispatch_move(&session, *x, *y)?,
            Input::Text(text) => self.dispatch_text(&session, text)?,
            Input::Fill(text) => self.dispatch_fill(&session, backend, text)?,
            Input::Select { value, requested } => {
                let result = self.option_sample(&session, backend, requested, Some(value))?;
                if result["invalid"] == true || result["pending"] == true {
                    return Err(AdapterError::InputRejected {
                        reason:
                            "select option missing, disabled, ambiguous or changed before dispatch"
                                .into(),
                    });
                }
                if result["sent"] != true {
                    return Err(AdapterError::InvalidResponse {
                        operation: "select".into(),
                        reason: "missing dispatch result".into(),
                    });
                }
            }
            Input::Key {
                key,
                code,
                modifiers,
            } => {
                self.dispatch_key(&session, key, code, *modifiers)?;
            }
            Input::Scroll { delta_x, delta_y } => {
                self.dispatch_scroll(&session, *delta_x, *delta_y)?;
            }
        }

        if let Some(mirror) = &mut self.mirror {
            mirror.acknowledge();
        }
        Ok(DispatchReceipt {
            acknowledged: true,
            sent_at: self.now(),
        })
    }

    fn navigate(&mut self, target: TargetId, url: &str) -> Result<(), AdapterError> {
        let session = self.ensure_session(target)?;
        let value = self.call(Some(&session), "Page.navigate", json!({ "url": url }))?;
        if let Some(error) = value.get("errorText").and_then(Value::as_str) {
            return Err(AdapterError::Protocol {
                method: "Page.navigate".to_owned(),
                message: error.to_owned(),
            });
        }
        if value.get("isDownload").and_then(Value::as_bool) == Some(true) {
            return Err(AdapterError::Protocol {
                method: "Page.navigate".to_owned(),
                message: "navigation resulted in a download".to_owned(),
            });
        }
        if let Some(loader) = value.get("loaderId").and_then(Value::as_str) {
            self.pending_loaders.insert(target, loader.to_owned());
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // bounded wait branches share one poll loop
    fn evaluate(
        &mut self,
        target: TargetId,
        expression: &str,
        world: EvalWorld,
        timeout_ms: u64,
    ) -> Result<EvalOutcome, AdapterError> {
        let session = self.ensure_session(target)?;
        let context_id = match world {
            EvalWorld::Main => None,
            EvalWorld::Isolated => Some(self.create_isolated_world(&session)?),
        };
        let bounded = timeout_ms.clamp(1, 10_000);
        let encoded = serde_json::to_string(expression).unwrap_or_else(|_| "\"\"".to_owned());
        let wrapped = format!(
            "Promise.race([(async () => (0, eval)({encoded}))(), new Promise((_, reject) => setTimeout(() => reject(new Error('__browser_state_eval_timeout__')), {bounded}))])"
        );
        let mut params = json!({
            "expression": wrapped,
            "returnByValue": true,
            "awaitPromise": true,
            "timeout": bounded + 500
        });
        if let Some(context_id) = context_id {
            params["contextId"] = json!(context_id);
        }
        let result = self.client.call_session_with_timeout(
            &session,
            "Runtime.evaluate",
            params,
            Duration::from_millis(bounded + 100),
        );
        self.ingest_transport_events();
        match result {
            Err(CdpError::Timeout { .. }) => Ok(EvalOutcome {
                value: None,
                exception: None,
                timed_out: true,
                world,
            }),
            Err(error) => Err(self.map_cdp_error("Runtime.evaluate", error)),
            Ok(value) => {
                if let Some(exception) = value.get("exceptionDetails") {
                    let text = exception
                        .pointer("/exception/description")
                        .and_then(Value::as_str)
                        .or_else(|| exception.get("text").and_then(Value::as_str))
                        .unwrap_or("JavaScript exception")
                        .to_owned();
                    if text.contains("__browser_state_eval_timeout__") {
                        return Ok(EvalOutcome {
                            value: None,
                            exception: None,
                            timed_out: true,
                            world,
                        });
                    }
                    return Ok(EvalOutcome {
                        value: None,
                        exception: Some(text),
                        timed_out: false,
                        world,
                    });
                }
                let result = value.get("result").unwrap_or(&Value::Null);
                let rendered = if let Some(value) = result.get("value") {
                    serde_json::to_string(value).ok()
                } else {
                    result
                        .get("description")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                };
                Ok(EvalOutcome {
                    value: rendered,
                    exception: None,
                    timed_out: false,
                    world,
                })
            }
        }
    }

    #[allow(clippy::too_many_lines)] // bounded wait branches share one poll loop
    fn wait(&mut self, predicate: &WaitPredicate) -> Result<WaitOutcome, AdapterError> {
        let (target, deadline) = match predicate {
            WaitPredicate::NavigationComplete { target }
            | WaitPredicate::Expression { target, .. } => (*target, Instant::now() + DEFAULT_WAIT),
            WaitPredicate::BoundedExpression {
                target, timeout_ms, ..
            }
            | WaitPredicate::NetworkIdle {
                target, timeout_ms, ..
            } => (
                *target,
                Instant::now() + Duration::from_millis((*timeout_ms).clamp(1, 10_000)),
            ),
        };
        let session = self.ensure_session(target)?;
        let mut last_value = None;

        loop {
            let observed = match predicate {
                WaitPredicate::NavigationComplete { .. } => {
                    let mut loader_matches = true;
                    if let Some(pending) = self.pending_loaders.get(&target).cloned() {
                        let value = self.call(Some(&session), "Page.getFrameTree", json!({}))?;
                        let entries = parse_frame_tree(&value).map_err(|reason| {
                            AdapterError::InvalidResponse {
                                operation: "Page.getFrameTree".to_owned(),
                                reason,
                            }
                        })?;
                        let current = entries
                            .iter()
                            .find(|entry| entry.parent_id.is_none())
                            .map(|entry| entry.loader_id.clone());
                        if current.as_deref() == Some(pending.as_str()) {
                            self.pending_loaders.remove(&target);
                        } else {
                            loader_matches = false;
                            last_value = current;
                        }
                    }
                    if loader_matches {
                        let value = self.call(
                            Some(&session),
                            "Runtime.evaluate",
                            json!({ "expression": "document.readyState", "returnByValue": true }),
                        )?;
                        let state = value
                            .get("result")
                            .and_then(|result| result.get("value"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                        last_value.clone_from(&state);
                        state.as_deref() == Some("complete")
                    } else {
                        false
                    }
                }
                WaitPredicate::Expression {
                    expression,
                    expected,
                    ..
                }
                | WaitPredicate::BoundedExpression {
                    expression,
                    expected,
                    ..
                } => {
                    let value = self.call(
                        Some(&session),
                        "Runtime.evaluate",
                        json!({
                            "expression": expression,
                            "returnByValue": true,
                            "awaitPromise": true,
                        }),
                    )?;
                    if let Some(exception) = value.get("exceptionDetails") {
                        last_value = exception
                            .get("text")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                        false
                    } else {
                        let result = value.get("result").unwrap_or(&Value::Null);
                        let actual = js_string(result);
                        last_value.clone_from(&actual);
                        match expected {
                            Some(expected) => actual.as_deref() == Some(expected.as_str()),
                            None => js_truthy(result),
                        }
                    }
                }
                WaitPredicate::NetworkIdle {
                    target, quiet_ms, ..
                } => {
                    self.ingest_transport_events();
                    let pending = self.pending_network.get(target).map_or(0, BTreeSet::len);
                    let quiet = self.network_last_activity.get(target).is_none_or(|at| {
                        at.elapsed() >= Duration::from_millis((*quiet_ms).clamp(1, 10_000))
                    });
                    last_value = Some(pending.to_string());
                    pending == 0 && quiet
                }
            };

            if observed {
                return Ok(WaitOutcome {
                    satisfied: true,
                    timed_out: false,
                    last_value,
                });
            }
            if Instant::now() >= deadline {
                self.pending_loaders.remove(&target);
                return Ok(WaitOutcome {
                    satisfied: false,
                    timed_out: true,
                    last_value,
                });
            }
            if matches!(predicate, WaitPredicate::NetworkIdle { .. }) {
                // This predicate sends no command. The blocking transport
                // otherwise never reads completions that arrive while waiting.
                let remaining = deadline.saturating_duration_since(Instant::now());
                match self.client.next_event(WAIT_POLL.min(remaining)) {
                    Ok(event) => self.handle_event(&event),
                    Err(CdpError::Timeout { .. }) => {}
                    Err(error) => return Err(self.map_cdp_error("NetworkIdle", error)),
                }
            } else {
                thread::sleep(WAIT_POLL);
            }
        }
    }
}

fn issue(kind: CaptureIssueKind, reason: String) -> CaptureIssue {
    CaptureIssue {
        scope: None,
        kind,
        reason,
    }
}

fn parse_frame_tree(value: &Value) -> Result<Vec<FrameEntry>, String> {
    let tree = value
        .get("frameTree")
        .ok_or_else(|| "frame tree result has no frameTree".to_owned())?;
    let mut entries = Vec::new();
    walk_frame_tree(tree, &mut entries)?;
    Ok(entries)
}

fn walk_frame_tree(tree: &Value, entries: &mut Vec<FrameEntry>) -> Result<(), String> {
    let frame = tree
        .get("frame")
        .ok_or_else(|| "frame tree node has no frame".to_owned())?;
    let cdp_id = frame
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "frame has no id".to_owned())?
        .to_owned();
    let loader_id = frame
        .get("loaderId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let url = frame
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let parent_id = frame
        .get("parentId")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    entries.push(FrameEntry {
        cdp_id,
        parent_id,
        loader_id,
        url,
    });

    if let Some(children) = tree.get("childFrames").and_then(Value::as_array) {
        for child in children {
            walk_frame_tree(child, entries)?;
        }
    }
    Ok(())
}

// Native browser defaults (submission, focus traversal, editing) require the
// virtual key as well as DOM key/code; keydown listeners alone do not prove
// that those defaults occurred.
fn command_virtual_key(key: &str) -> Option<u32> {
    Some(match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Escape" => 27,
        " " => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Delete" => 46,
        _ => return None,
    })
}

fn mouse_button(button: MouseButton) -> (&'static str, u32) {
    match button {
        MouseButton::Left => ("left", 1),
        MouseButton::Middle => ("middle", 4),
        MouseButton::Right => ("right", 2),
    }
}

fn is_missing_node(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("no node")
        || message.contains("could not find node")
        || message.contains("could not find object")
        || message.contains("cannot find context")
        || message.contains("node is detached")
        || (message.contains("backend") && message.contains("not found"))
}

#[allow(clippy::cast_possible_truncation)] // CDP accepts integer coordinates; the value is clamped first
fn coordinate(value: f64) -> i64 {
    value.round().clamp(-1.0e9, 1.0e9) as i64
}

fn js_truthy(result: &Value) -> bool {
    let Some(kind) = result.get("type").and_then(Value::as_str) else {
        return false;
    };
    match result.get("value") {
        Some(Value::Null) | None => matches!(kind, "object" | "function" | "symbol" | "bigint"),
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_f64().is_some_and(|number| number != 0.0),
        Some(Value::String(value)) => !value.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

fn js_string(result: &Value) -> Option<String> {
    if let Some(value) = result.get("value") {
        return match value {
            Value::Null => Some("null".to_owned()),
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        };
    }
    result
        .get("type")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn ax_value(node: &Value, field: &str) -> Option<String> {
    node.get(field)
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn string_field(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

/// Reads a cookie seed file: a JSON array of `{name, value, url}` objects.
///
/// Only the fields `Network.setCookie` needs are forwarded, so a recorded seed
/// cannot smuggle unrelated launch state into the profile.
fn cdp_url() -> Result<Option<String>, CdpError> {
    match std::env::var(CDP_URL_ENV) {
        Ok(url) if url.trim().is_empty() => Ok(None),
        Ok(url) => Ok(Some(url.trim().to_owned())),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(CdpError::Launch(format!(
            "{CDP_URL_ENV} is not valid UTF-8"
        ))),
    }
}

fn read_cookie_seed(path: &Path) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("read failed: {error}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("invalid JSON: {error}"))?;
    let rows = value
        .as_array()
        .ok_or_else(|| "expected a JSON array of cookies".to_owned())?;
    let mut cookies = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let object = row
            .as_object()
            .ok_or_else(|| format!("cookie {index} is not an object"))?;
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("cookie {index} has no name"))?;
        let value = object
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("cookie {index} has no value"))?;
        let url = object
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| !url.is_empty())
            .ok_or_else(|| format!("cookie {index} has no url"))?;
        cookies.push(json!({ "name": name, "value": value, "url": url }));
    }
    Ok(cookies)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn ax_links_and_missing_parents_stay_local_to_the_target() {
        let mut capture = CaptureAccumulator::default();
        let snapshot = json!({
            "strings":["frame","BUTTON"],
            "documents":[{"frameId":0,"nodes":{"nodeName":[1],"backendNodeId":[7]}}]
        });
        for (target, nodes) in [
            (3, json!([{"nodeId":"first","backendDOMNodeId":7}])),
            (1, json!([])),
            (
                2,
                json!([{"nodeId":"last","parentId":"first","backendDOMNodeId":7}]),
            ),
        ] {
            let target = TargetId::new(target);
            capture.documents.push(DocumentCapture {
                target,
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: String::new(),
                base_url: None,
                title: String::new(),
                nodes: parse_snapshot(&snapshot, &[]).unwrap().remove(0).nodes,
            });
            capture.append_ax(target, parse_ax(&json!({"nodes":nodes}), None).unwrap());
        }
        assert_eq!(capture.link_accessibility(), 1);
        let links: Vec<_> = capture
            .documents
            .iter()
            .map(|d| d.nodes[0].ax_node_id.as_deref())
            .collect();
        assert_eq!(links, [Some("first"), None, Some("last")]);
        assert_eq!(capture.ax_nodes[0].ax_id, "first");
        assert_eq!(capture.ax_nodes[1].ax_id, "last");
    }

    #[test]
    fn isolate_only_proven_foreign_iframe_targets() {
        let inventory = OopifInventory::from_infos(&[
            json!({"type":"iframe","targetId":"nested","parentId":"first"}),
            json!({"type":"iframe","targetId":"first","parentId":"a","parentFrameId":"a"}),
            json!({"type":"iframe","targetId":"second","parentId":"a","parentFrameId":"a"}),
            json!({"type":"page","targetId":"a"}),
            json!({"type":"page","targetId":"b"}),
            json!({"type":"iframe","targetId":"unknown","parentFrameId":"a"}),
            json!({"type":"iframe","targetId":"orphan","parentId":"gone"}),
            json!({"type":"iframe","targetId":"cycle","parentId":"cycle"}),
        ]);
        assert_eq!(inventory.relevant(&BTreeSet::from(["b"])), 3);
        assert_eq!(inventory.relevant(&BTreeSet::from(["a"])), 6);
        assert_eq!(inventory.relevant(&BTreeSet::from(["a", "b"])), 6);
        assert!(!inventory.parents.contains_key("a"));
    }

    #[test]
    fn duplicate_ax_only_preserves_independent_full_dom_and_layout() {
        let request = CaptureRequest::initial();
        let mut snapshot = CaptureAccumulator::default();
        snapshot.issue(CaptureIssueKind::DuplicateAxNode, "duplicate".into());
        let check = |snapshot: &CaptureAccumulator, partial, expected| {
            let evidence = capture_evidence(
                &request,
                &request.scopes,
                Coverage::Partial,
                partial,
                snapshot,
            );
            let kinds = &evidence[&request.scopes[0]].captured;
            assert_eq!(kinds[&DataKind::Dom], expected);
            assert_eq!(kinds[&DataKind::Layout], expected);
            assert_eq!(kinds[&DataKind::Accessibility], Coverage::Partial);
        };
        check(&snapshot, false, Coverage::CompleteInScope);
        check(&snapshot, true, Coverage::Partial);
        snapshot.issue(CaptureIssueKind::FrameDetached, "drift".into());
        check(&snapshot, false, Coverage::Partial);
    }

    fn seed_file(body: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "browser-state-cookie-seed-{}-{}.json",
            std::process::id(),
            body.len()
        ));
        let mut file = std::fs::File::create(&path).expect("create seed file");
        file.write_all(body.as_bytes()).expect("write seed file");
        path
    }

    #[test]
    fn reads_a_cookie_seed() {
        let path =
            seed_file(r#"[{"name":"consent","value":"2026-11-30","url":"https://example.com/"}]"#);
        let cookies = read_cookie_seed(&path).expect("seed");
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[0]["name"], "consent");
        assert_eq!(cookies[0]["url"], "https://example.com/");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_a_non_array_seed() {
        let path = seed_file("{}");
        let error = read_cookie_seed(&path).expect_err("object is not a seed");
        assert!(error.contains("array"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_a_cookie_without_a_url() {
        let path = seed_file(r#"[{"name":"a","value":"b"}]"#);
        let error = read_cookie_seed(&path).expect_err("missing url");
        assert!(error.contains("url"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn reports_a_missing_seed_file() {
        let path = std::env::temp_dir().join("browser-state-cookie-seed-missing.json");
        let _ = std::fs::remove_file(&path);
        let error = read_cookie_seed(&path).expect_err("missing file");
        assert!(error.contains("read failed"));
    }

    #[test]
    fn live_material_candidates_use_the_shared_cascade() {
        let value = json!({
            "tag": "input",
            "type": "submit",
            "previousLabelText": "Send",
            "submitValue": "Submit"
        });
        let candidates = material_candidates(&value);
        let (name, provenance) = state_core::projection::computed_name_from_candidates(&candidates)
            .expect("computed name");
        assert_eq!(name, "Send");
        assert_eq!(
            provenance,
            state_core::projection::Provenance::Rule("label-sibling".to_owned())
        );
    }
}
