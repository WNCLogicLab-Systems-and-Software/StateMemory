use crate::authorization::SharedPolicyState;
use crate::ipc::{current_uid, ensure_secure_socket_parent, peer_credentials, remove_stale_socket};
use crate::protocol::{
    canonical_json_bytes, validate_live_event, ProtocolValidationError, LIVE_SCHEMA_VERSION,
};
use crate::storage::{get_event_by_id, visible_v1_revision_through, EventRecord, StorageError};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
#[cfg(not(unix))]
use std::time::Duration;

const DEFAULT_MAX_CLIENT_QUEUE_BYTES: usize = 256 * 1024;

#[derive(Debug)]
pub enum LiveServerError {
    Protocol(ProtocolValidationError),
    Storage(StorageError),
    Io(std::io::Error),
    Invalid(&'static str),
}

impl fmt::Display for LiveServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(error) => write!(formatter, "{error}"),
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for LiveServerError {}

impl From<ProtocolValidationError> for LiveServerError {
    fn from(value: ProtocolValidationError) -> Self {
        Self::Protocol(value)
    }
}

impl From<StorageError> for LiveServerError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<std::io::Error> for LiveServerError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Debug)]
struct ClientState {
    stream: UnixStream,
    queue: VecDeque<Vec<u8>>,
    queued_bytes: usize,
}

#[derive(Default)]
struct ClientRegistry {
    generation: Option<u64>,
    entries: HashMap<i32, ClientState>,
}

impl ClientRegistry {
    fn synchronize(&mut self, generation: Option<u64>) {
        // Closing the entire stream is necessary if a previous frame was only
        // partially written: removing its suffix and continuing would corrupt NDJSON.
        if generation.is_none() || self.generation != generation {
            self.entries.clear();
            self.generation = generation;
        }
    }
}

pub struct LiveEventServer {
    socket_path: PathBuf,
    max_client_queue_bytes: usize,
    clients: Arc<Mutex<ClientRegistry>>,
    policy: Option<Arc<SharedPolicyState>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LiveEventServer {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self::with_queue_limit(socket_path, DEFAULT_MAX_CLIENT_QUEUE_BYTES)
            .expect("default live-event queue limit is valid")
    }

    pub fn with_queue_limit(
        socket_path: impl Into<PathBuf>,
        max_client_queue_bytes: usize,
    ) -> Result<Self, LiveServerError> {
        if max_client_queue_bytes == 0 {
            return Err(LiveServerError::Invalid(
                "max_client_queue_bytes must be positive",
            ));
        }
        Ok(Self {
            socket_path: socket_path.into(),
            max_client_queue_bytes,
            clients: Arc::new(Mutex::new(ClientRegistry::default())),
            policy: None,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        })
    }

    /// Resident production sockets must be bound to the shared policy.
    pub fn with_policy(socket_path: impl Into<PathBuf>, policy: Arc<SharedPolicyState>) -> Self {
        let mut server = Self::new(socket_path);
        server.policy = Some(policy);
        server
    }

    pub fn client_count(&self) -> usize {
        self.clients
            .lock()
            .map(|clients| clients.entries.len())
            .unwrap_or_default()
    }

    pub fn start(&mut self) -> Result<(), LiveServerError> {
        if self.thread.is_some() {
            return Ok(());
        }

        ensure_secure_socket_parent(&self.socket_path)
            .map_err(|_| LiveServerError::Invalid("runtime_directory_invalid"))?;
        remove_stale_socket(&self.socket_path)
            .map_err(|_| LiveServerError::Invalid("socket_path_invalid"))?;

        let listener = UnixListener::bind(&self.socket_path)?;
        fs::set_permissions(&self.socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let clients = Arc::clone(&self.clients);
        let stop = Arc::clone(&self.stop);
        let policy = self.policy.clone();
        stop.store(false, Ordering::Release);

        self.thread = Some(thread::spawn(move || {
            service_clients(&listener, &clients, policy.as_deref());
            while !stop.load(Ordering::Acquire) {
                let has_clients = clients
                    .lock()
                    .map(|registry| !registry.entries.is_empty())
                    .unwrap_or(true);
                if has_clients {
                    service_clients(&listener, &clients, policy.as_deref());
                    poll_listener(&listener, 5);
                } else if poll_listener(&listener, 100) {
                    service_clients(&listener, &clients, policy.as_deref());
                }
            }
        }));
        Ok(())
    }

    /// Raw wire publication is available only on explicitly unmanaged servers.
    /// It cannot bypass the resident socket's policy and attribution gates.
    pub fn publish(&self, event: &Value) -> Result<(), LiveServerError> {
        if self.policy.is_some() {
            return Err(LiveServerError::Invalid("live_policy_token_required"));
        }
        validate_live_event(event)?;
        let mut registry = self
            .clients
            .lock()
            .map_err(|_| LiveServerError::Invalid("live client lock poisoned"))?;
        enqueue(&mut registry.entries, event, self.max_client_queue_bytes);
        Ok(())
    }

    /// Publish observations admitted under one generation. Database reads and
    /// serialization happen outside the shared policy lock; enqueue rechecks
    /// the exact generation under that lock before admitting any bytes.
    pub fn publish_authorized_event_ids(
        &self,
        database_path: &Path,
        event_ids: &[i64],
        expected_generation: u64,
    ) -> Result<(), LiveServerError> {
        let policy = self
            .policy
            .as_ref()
            .ok_or(LiveServerError::Invalid("live_policy_missing"))?;
        let Ok((config, auth, generation)) = policy.authorized_snapshot() else {
            return Ok(());
        };
        if generation != expected_generation || config.database_path.as_path() != database_path {
            return Ok(());
        }
        for event_id in event_ids {
            if auth.verify_current().is_err() {
                return Ok(());
            }
            let Some(wire) = visible_wire(database_path, *event_id, auth.authorized_profiles())?
            else {
                continue;
            };
            if !self.enqueue_authorized(expected_generation, database_path, &wire)? {
                break;
            }
        }
        Ok(())
    }

    fn enqueue_authorized(
        &self,
        expected_generation: u64,
        database_path: &Path,
        event: &Value,
    ) -> Result<bool, LiveServerError> {
        let policy = self
            .policy
            .as_ref()
            .ok_or(LiveServerError::Invalid("live_policy_missing"))?;
        policy.with_live_policy(|admission| {
            let mut registry = self
                .clients
                .lock()
                .map_err(|_| LiveServerError::Invalid("live client lock poisoned"))?;
            let generation = admission.as_ref().map(|(generation, _, _)| *generation);
            registry.synchronize(generation);
            let Some((generation, config, _)) = admission else {
                return Ok(false);
            };
            if generation != expected_generation || config.database_path.as_path() != database_path
            {
                return Ok(false);
            }
            enqueue(&mut registry.entries, event, self.max_client_queue_bytes);
            Ok(true)
        })
    }

    pub fn close(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Ok(mut clients) = self.clients.lock() {
            clients.synchronize(None);
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for LiveEventServer {
    fn drop(&mut self) {
        self.close();
    }
}

fn poll_listener(listener: &UnixListener, timeout_ms: i32) -> bool {
    #[cfg(unix)]
    {
        let mut pfd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd as *mut libc::pollfd, 1, timeout_ms.max(0)) };
        rc > 0 && (pfd.revents & libc::POLLIN) != 0
    }
    #[cfg(not(unix))]
    {
        thread::sleep(Duration::from_millis(timeout_ms.max(0) as u64));
        false
    }
}

// The production loop and deterministic socket regressions share this tick.
fn service_clients(
    listener: &UnixListener,
    clients: &Mutex<ClientRegistry>,
    policy: Option<&SharedPolicyState>,
) {
    if let Some(policy) = policy {
        policy.with_live_policy(|admission| {
            if let Ok(mut registry) = clients.lock() {
                let generation = admission.map(|(generation, _, _)| generation);
                registry.synchronize(generation);
                if generation.is_some() {
                    accept_available(listener, &mut registry.entries);
                    drain_clients(&mut registry.entries);
                } else {
                    // Reject queued connections too, rather than silently
                    // carrying subscriptions across an invalid policy.
                    for _ in 0..64 {
                        if listener.accept().is_err() {
                            break;
                        }
                    }
                }
            }
        });
    } else if let Ok(mut registry) = clients.lock() {
        accept_available(listener, &mut registry.entries);
        drain_clients(&mut registry.entries);
    }
}

fn enqueue(clients: &mut HashMap<i32, ClientState>, event: &Value, limit: usize) {
    let mut payload = canonical_json_bytes(event);
    payload.push(b'\n');
    clients.retain(|_, client| {
        if client.queued_bytes.saturating_add(payload.len()) > limit {
            return false;
        }
        client.queued_bytes += payload.len();
        client.queue.push_back(payload.clone());
        true
    });
}

fn accept_available(listener: &UnixListener, clients: &mut HashMap<i32, ClientState>) {
    // Bound admission work per tick while holding the shared policy lock.
    for _ in 0..64 {
        let (stream, _) = match listener.accept() {
            Ok(connection) => connection,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return,
            Err(_) => return,
        };

        let credentials = match peer_credentials(&stream) {
            Ok(credentials) => credentials,
            Err(_) => continue,
        };
        if credentials.uid != current_uid() {
            continue;
        }
        if stream.set_nonblocking(true).is_err() {
            continue;
        }

        let fileno = stream.as_raw_fd();
        clients.insert(
            fileno,
            ClientState {
                stream,
                queue: VecDeque::new(),
                queued_bytes: 0,
            },
        );
    }
}

fn drain_clients(clients: &mut HashMap<i32, ClientState>) {
    let mut drop_clients = Vec::new();

    for (fileno, client) in clients.iter_mut() {
        let Some(mut payload) = client.queue.pop_front() else {
            continue;
        };

        match client.stream.write(&payload) {
            Ok(0) => drop_clients.push(*fileno),
            Ok(sent) => {
                client.queued_bytes = client.queued_bytes.saturating_sub(sent);
                if sent < payload.len() {
                    payload.drain(..sent);
                    client.queue.push_front(payload);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                client.queue.push_front(payload);
            }
            Err(_) => drop_clients.push(*fileno),
        }
    }

    for fileno in drop_clients {
        clients.remove(&fileno);
    }
}

pub fn publish_event_ids(
    database_path: &Path,
    event_ids: &[i64],
    server: &LiveEventServer,
) -> Result<(), LiveServerError> {
    publish_event_ids_with_profiles(database_path, event_ids, server, None)
}

pub fn publish_event_ids_with_profiles(
    database_path: &Path,
    event_ids: &[i64],
    server: &LiveEventServer,
    enabled_profiles: Option<&[crate::profile::Profile]>,
) -> Result<(), LiveServerError> {
    let profiles =
        enabled_profiles.ok_or(LiveServerError::Invalid("live_profile_scope_required"))?;
    for event_id in event_ids {
        if let Some(wire) = visible_wire(database_path, *event_id, profiles)? {
            server.publish(&wire)?;
        }
    }
    Ok(())
}

fn visible_wire(
    database_path: &Path,
    event_id: i64,
    profiles: &[crate::profile::Profile],
) -> Result<Option<Value>, LiveServerError> {
    let event = get_event_by_id(database_path, event_id)?;
    if !event.attribution.is_visible_in_ordinary_view(profiles) {
        return Ok(None);
    }
    let revision = visible_v1_revision_through(database_path, profiles, event_id)?;
    Ok(Some(state_event_to_wire(&event, revision)?))
}

fn state_event_to_wire(
    event: &EventRecord,
    visible_revision: i64,
) -> Result<Value, LiveServerError> {
    let (category, event_type, before, after) = wire_change(event)?;

    let mut wire = json!({
        "protocol": "logiclab-statememory-event",
        "schema_version": LIVE_SCHEMA_VERSION,
        "event_id": format!("sm-visible-{visible_revision}"),
        "revision": visible_revision,
        "origin": "statememory",
        "occurred_at": event.occurred_at,
        "observed_at": event.recorded_at,
        "category": category,
        "event_type": event_type,
        "subject": event.subject,
        "confidence": event.confidence,
        "before": before,
        "after": after,
    });
    if event.category == "project" {
        let before = event.before_state.as_ref().and_then(|s| {
            crate::collectors::git_relationships::project(&s["git"]["relationships"])
        });
        let after = event.after_state.as_ref().and_then(|s| {
            crate::collectors::git_relationships::project(&s["git"]["relationships"])
        });
        if before.is_some() || after.is_some() {
            wire["project_relationships"] = json!({"before":before,"after":after});
        }
    }
    validate_live_event(&wire)?;
    Ok(wire)
}

type WireChange = (&'static str, String, Option<Value>, Option<Value>);

fn wire_change(event: &EventRecord) -> Result<WireChange, LiveServerError> {
    if event.event_type.starts_with("project_environment_") {
        let suffix = match event.event_type.as_str() {
            "project_environment_discovered" => "discovered",
            "project_environment_changed" => "changed",
            "project_environment_removed" => "removed",
            _ => return Err(LiveServerError::Invalid("unsupported live event type")),
        };
        return Ok(("environment", format!("environment.{suffix}"), None, None));
    }

    if event.event_type.starts_with("runtime_") {
        let suffix = match event.event_type.as_str() {
            "runtime_discovered" => "discovered",
            "runtime_state_changed" => "changed",
            "runtime_removed" => "removed",
            _ => return Err(LiveServerError::Invalid("unsupported live event type")),
        };
        return Ok((
            "runtime",
            format!("runtime.{suffix}"),
            runtime_state(event.before_state.as_ref()),
            runtime_state(event.after_state.as_ref()),
        ));
    }

    if event.event_type.starts_with("project_") {
        let before_git = git_state(event.before_state.as_ref());
        let after_git = git_state(event.after_state.as_ref());

        if event.event_type == "project_state_changed" && before_git != after_git {
            let kind = if field_changed(before_git.as_ref(), after_git.as_ref(), "branch") {
                "branch.changed"
            } else if field_changed(before_git.as_ref(), after_git.as_ref(), "head") {
                "head.changed"
            } else if field_changed(before_git.as_ref(), after_git.as_ref(), "dirty") {
                "worktree.changed"
            } else {
                "repository.changed"
            };
            return Ok(("git", kind.to_owned(), before_git, after_git));
        }

        let suffix = match event.event_type.as_str() {
            "project_discovered" => "discovered",
            "project_state_changed" => "changed",
            "project_removed" => "removed",
            _ => return Err(LiveServerError::Invalid("unsupported live event type")),
        };
        return Ok((
            "project",
            format!("project.{suffix}"),
            project_state(event.before_state.as_ref()),
            project_state(event.after_state.as_ref()),
        ));
    }

    Err(LiveServerError::Invalid("unsupported live event type"))
}

fn field_changed(before: Option<&Value>, after: Option<&Value>, field: &str) -> bool {
    before.and_then(|value| value.get(field)) != after.and_then(|value| value.get(field))
}

fn git_state(state: Option<&Value>) -> Option<Value> {
    let state = state?.as_object()?;
    let git = state.get("git").and_then(Value::as_object).unwrap_or(state);
    if !git.contains_key("is_repo") {
        return None;
    }

    Some(crate::command_failure_projection::git_wire_state(git))
}

fn project_state(state: Option<&Value>) -> Option<Value> {
    let state = state?.as_object()?;
    let name = state.get("name")?.as_str()?.trim();
    let path = state.get("path")?.as_str()?.trim();
    if name.is_empty() || path.is_empty() {
        return None;
    }

    let mut types = state
        .get("types")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    types.sort();

    Some(json!({
        "name": name,
        "path": path,
        "types": types,
    }))
}

fn runtime_state(state: Option<&Value>) -> Option<Value> {
    let state = state?.as_object()?;
    let name = state.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }

    Some(json!({
        "name": name,
        "version": optional_string(state, "version"),
        "executable_path": optional_string(state, "executable_path"),
        "real_path": optional_string(state, "real_path"),
        "manager": optional_string(state, "manager"),
        "source": optional_string(state, "source"),
        "scope": optional_string(state, "scope"),
        "project": optional_string(state, "project"),
        "active_on_path": state
            .get("active_on_path")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }))
}

fn optional_string(state: &Map<String, Value>, field: &str) -> Value {
    state
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(|value| Value::String(value.to_owned()))
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, record_event, NewEvent};
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    fn connect(path: &Path) -> UnixStream {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match UnixStream::connect(path) {
                Ok(stream) => return stream,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if Instant::now() >= deadline {
                        panic!("live socket was not created");
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("live socket connection failed: {error}"),
            }
        }
    }

    #[test]
    fn policy_tick_discards_partial_frame_and_queued_tail_before_next_write() {
        use crate::config::load_observer_config;

        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        let cfg_path = root.path().join("config.json");
        let mut cfg = json!({
            "database_path": db,
            "projects_root": root.path().join("projects"),
            "generated_root": root.path().join("generated"),
            "project_metadata_path": root.path().join("projects.json"),
            "profiles": ["developer"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["developer"]
        });
        fs::write(&cfg_path, cfg.to_string()).unwrap();
        let admitted = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
        let policy = Arc::new(SharedPolicyState::new(admitted, false, None, None, None).unwrap());
        let (_, _, generation) = policy.authorized_snapshot().unwrap();
        let socket_path = root.path().join("live.sock");
        let server = LiveEventServer::with_policy(&socket_path, Arc::clone(&policy));
        let listener = UnixListener::bind(&socket_path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut client = UnixStream::connect(&socket_path).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let tick = || service_clients(&listener, &server.clients, Some(&policy));
        tick();
        assert_eq!(server.client_count(), 1);
        // Linux AF_UNIX stream with a deliberately small send buffer. No worker
        // timing or sleep is needed: each tick writes at most one frame prefix.
        {
            let registry = server.clients.lock().unwrap();
            let stream = &registry.entries.values().next().unwrap().stream;
            let bytes: libc::c_int = 1024;
            // SAFETY: live socket fd and a valid initialized integer option.
            assert_eq!(
                unsafe {
                    libc::setsockopt(
                        stream.as_raw_fd(),
                        libc::SOL_SOCKET,
                        libc::SO_SNDBUF,
                        (&bytes as *const libc::c_int).cast(),
                        std::mem::size_of_val(&bytes) as libc::socklen_t,
                    )
                },
                0
            );
        }
        let long_path = format!("/synthetic/{}", "x".repeat(3900));
        let state =
            json!({"name":"fixture-runtime", "executable_path":long_path, "real_path":long_path});
        let id = record_event(
            &db,
            NewEvent {
                occurred_at: "2026-01-01T00:00:00Z",
                recorded_at: "2026-01-01T00:00:00Z",
                event_type: "runtime_state_changed",
                category: "runtime",
                subject: "synthetic-revoked-runtime",
                source: "statememory",
                observation_type: "observed",
                confidence: "direct",
                before_state: Some(&state),
                after_state: Some(&state),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        server
            .publish_authorized_event_ids(&db, &[id], generation)
            .unwrap();
        let queued_before = server
            .clients
            .lock()
            .unwrap()
            .entries
            .values()
            .next()
            .unwrap()
            .queued_bytes;
        tick();
        let queued_after = server
            .clients
            .lock()
            .unwrap()
            .entries
            .values()
            .next()
            .unwrap()
            .queued_bytes;
        assert!(
            queued_after > 0 && queued_after < queued_before,
            "must reproduce partial socket write"
        );
        // A second frame waits behind the partial frame.
        server
            .publish_authorized_event_ids(&db, &[id], generation)
            .unwrap();
        cfg["profiles"] = json!([]);
        fs::write(&cfg_path, cfg.to_string()).unwrap();
        assert!(policy.reload_if_changed()); // another component recognizes revocation first
        tick();
        assert_eq!(server.client_count(), 0);
        let mut received = Vec::new();
        client.read_to_end(&mut received).unwrap();
        assert_eq!(received.len(), queued_before - queued_after);
        assert!(
            !received.contains(&b'\n'),
            "truncated frame cannot be followed by another frame"
        );

        // Restore identical config (observed A -> B -> A). Old producer tokens
        // are rejected even though the config fingerprint has returned to A.
        cfg["profiles"] = json!(["developer"]);
        fs::write(&cfg_path, cfg.to_string()).unwrap();
        let (_, _, new_generation) = policy.authorized_snapshot().unwrap();
        assert_ne!(new_generation, generation);
        let mut fresh = UnixStream::connect(&socket_path).unwrap();
        fresh
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        tick();
        assert_eq!(server.client_count(), 1);
        server
            .publish_authorized_event_ids(&db, &[id], generation)
            .unwrap();
        assert_eq!(
            server
                .clients
                .lock()
                .unwrap()
                .entries
                .values()
                .next()
                .unwrap()
                .queued_bytes,
            0
        );
        server
            .publish_authorized_event_ids(&db, &[id], new_generation)
            .unwrap();
        tick();
        let mut line = Vec::new();
        use std::io::BufRead;
        std::io::BufReader::new(&mut fresh)
            .read_until(b'\n', &mut line)
            .unwrap();
        let wire: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(wire["schema_version"], LIVE_SCHEMA_VERSION);
        assert_eq!(wire["event_id"], "sm-visible-1");
        assert_eq!(wire["subject"], "synthetic-revoked-runtime");
    }

    #[test]
    fn project_git_event_projects_without_internal_fields() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let before = json!({
            "name": "SyntheticProject",
            "path": "/synthetic/projects/SyntheticProject",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "main",
                "head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "last_commit_at": "2026-08-19T18:59:00Z",
                "remote": "https://example.invalid/synthetic-project",
                "dirty": false
            },
            "secret_internal": "never-wire"
        });
        let after = json!({
            "name": "SyntheticProject",
            "path": "/synthetic/projects/SyntheticProject",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "feature/test",
                "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://example.invalid/synthetic-project",
                "dirty": false
            },
            "secret_internal": "still-never-wire"
        });

        let event_id = record_event(
            &database,
            NewEvent {
                occurred_at: "2026-08-19T19:00:01Z",
                recorded_at: "2026-08-19T19:00:01Z",
                event_type: "project_state_changed",
                category: "project",
                subject: "SyntheticProject",
                source: "statememory-live",
                observation_type: "observed",
                confidence: "direct",
                before_state: Some(&before),
                after_state: Some(&after),
                details: None,
                event_key: None,
            },
        )
        .unwrap();

        let wire = state_event_to_wire(&get_event_by_id(&database, event_id).unwrap(), 1).unwrap();
        assert_eq!(wire["category"], "git");
        assert_eq!(wire["event_type"], "branch.changed");
        assert_eq!(wire["before"]["branch"], "main");
        assert_eq!(wire["after"]["branch"], "feature/test");
        assert!(!wire.to_string().contains("secret_internal"));
        validate_live_event(&wire).unwrap();
    }

    #[test]
    fn live_server_sends_complete_ndjson_event() {
        let root = tempdir().unwrap();
        let socket_path = root.path().join("runtime/live.sock");
        let mut server = LiveEventServer::new(&socket_path);
        server.start().unwrap();

        let mut client = connect(&socket_path);
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while server.client_count() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }

        let event = json!({
            "protocol": "logiclab-statememory-event",
            "schema_version": 1,
            "event_id": "sm-43",
            "revision": 43,
            "origin": "statememory",
            "occurred_at": "2026-08-19T19:00:01Z",
            "observed_at": "2026-08-19T19:00:01Z",
            "category": "git",
            "event_type": "branch.changed",
            "subject": "SyntheticProject",
            "confidence": "direct",
            "before": {
                "is_repo": true,
                "branch": "main",
                "head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "last_commit_at": "2026-08-19T18:59:00Z",
                "remote": "https://example.invalid/synthetic-project",
                "dirty": false
            },
            "after": {
                "is_repo": true,
                "branch": "feature/test",
                "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://example.invalid/synthetic-project",
                "dirty": false
            }
        });
        server.publish(&event).unwrap();

        let mut received = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            client.read_exact(&mut byte).unwrap();
            received.push(byte[0]);
            if byte[0] == b'\n' {
                break;
            }
        }

        let decoded: Value = serde_json::from_slice(&received).unwrap();
        assert_eq!(decoded["event_id"], "sm-43");
        validate_live_event(&decoded).unwrap();
    }

    #[test]
    fn bounded_queue_drops_slow_client_without_blocking_publisher() {
        let root = tempdir().unwrap();
        let socket_path = root.path().join("runtime/live.sock");
        let mut server = LiveEventServer::with_queue_limit(&socket_path, 128).unwrap();
        server.start().unwrap();
        let _client = connect(&socket_path);

        let deadline = Instant::now() + Duration::from_secs(2);
        while server.client_count() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }

        let event = json!({
            "protocol": "logiclab-statememory-event",
            "schema_version": 1,
            "event_id": "sm-43",
            "revision": 43,
            "origin": "statememory",
            "occurred_at": "2026-08-19T19:00:01Z",
            "observed_at": "2026-08-19T19:00:01Z",
            "category": "git",
            "event_type": "branch.changed",
            "subject": "SyntheticProject",
            "confidence": "direct",
            "before": {
                "is_repo": true,
                "branch": "main",
                "head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "last_commit_at": "2026-08-19T18:59:00Z",
                "remote": "https://example.invalid/synthetic-project",
                "dirty": false
            },
            "after": {
                "is_repo": true,
                "branch": "feature/test",
                "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://example.invalid/synthetic-project",
                "dirty": false
            }
        });

        server.publish(&event).unwrap();
        assert_eq!(server.client_count(), 0);
    }
}

#[cfg(test)]
mod git_04a_projection_tests {
    use super::*;
    #[test]
    fn f05_live_preserves_unknown_and_degraded_git() {
        let state =
            serde_json::json!({"git":{"is_repo":null,"dirty":null,"probe_status":"failed"}});
        let value = git_state(Some(&state)).unwrap();
        assert!(value["is_repo"].is_null());
        assert!(value["dirty"].is_null());
        assert_eq!(value["probe_status"], "failed");
    }
}

#[cfg(test)]
mod relationships_04b_tests {
    use super::*;
    #[test]
    fn b04_live_extensions_are_sanitized_without_changing_six_git_fields() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("state.db");
        crate::storage::initialize_database(&db).unwrap();
        let rel = json!({"identity_status":"verified","repository_ref":format!("repo:{}","a".repeat(64)),"worktree_ref":format!("worktree:{}","b".repeat(64)),"private_field":"private-live-relation-canary","upstream":{"status":"not_configured","probe_status":"verified"}});
        let state = json!({"name":"repo","path":"/synthetic/repo","types":[],"git":{"is_repo":true,"branch":"main","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","last_commit_at":"2026-01-01T00:00:00Z","remote":null,"dirty":false,"probe_status":"healthy","relationships":rel}});
        let id = crate::storage::record_event(
            &db,
            crate::storage::NewEvent {
                occurred_at: "2026-01-01T00:00:00Z",
                recorded_at: "2026-01-01T00:00:00Z",
                event_type: "project_discovered",
                category: "project",
                subject: "repo",
                source: "fixture",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&state),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        let e = crate::storage::get_event_by_id(&db, id).unwrap();
        let wire = state_event_to_wire(&e, 1).unwrap();
        assert_eq!(
            wire["project_relationships"]["after"]["repository_ref"],
            state["git"]["relationships"]["repository_ref"]
        );
        assert!(!wire.to_string().contains("private-live-relation-canary"));
        validate_live_event(&wire).unwrap();
        let git = git_state(Some(&state)).unwrap();
        assert_eq!(git.as_object().unwrap().len(), 6);
    }
}
