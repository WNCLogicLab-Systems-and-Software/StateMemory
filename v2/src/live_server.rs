use crate::ipc::{current_uid, ensure_secure_socket_parent, peer_credentials, remove_stale_socket};
use crate::protocol::{canonical_json_bytes, validate_live_event, ProtocolValidationError};
use crate::storage::{get_event_by_id, EventRecord, StorageError};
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

pub struct LiveEventServer {
    socket_path: PathBuf,
    max_client_queue_bytes: usize,
    clients: Arc<Mutex<HashMap<i32, ClientState>>>,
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
            clients: Arc::new(Mutex::new(HashMap::new())),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        })
    }

    pub fn client_count(&self) -> usize {
        self.clients
            .lock()
            .map(|clients| clients.len())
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
        stop.store(false, Ordering::Release);

        self.thread = Some(thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                accept_available(&listener, &clients);
                drain_clients(&clients);
                thread::sleep(Duration::from_millis(5));
            }
        }));
        Ok(())
    }

    pub fn publish(&self, event: &Value) -> Result<(), LiveServerError> {
        validate_live_event(event)?;
        let mut payload = canonical_json_bytes(event);
        payload.push(b'\n');

        let mut clients = self
            .clients
            .lock()
            .map_err(|_| LiveServerError::Invalid("live client lock poisoned"))?;
        let mut drop_clients = Vec::new();

        for (fileno, client) in clients.iter_mut() {
            if client.queued_bytes.saturating_add(payload.len()) > self.max_client_queue_bytes {
                drop_clients.push(*fileno);
                continue;
            }
            client.queued_bytes += payload.len();
            client.queue.push_back(payload.clone());
        }

        for fileno in drop_clients {
            clients.remove(&fileno);
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Ok(mut clients) = self.clients.lock() {
            clients.clear();
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for LiveEventServer {
    fn drop(&mut self) {
        self.close();
    }
}

fn accept_available(listener: &UnixListener, clients: &Arc<Mutex<HashMap<i32, ClientState>>>) {
    loop {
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
        if let Ok(mut clients) = clients.lock() {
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
}

fn drain_clients(clients: &Arc<Mutex<HashMap<i32, ClientState>>>) {
    let Ok(mut clients) = clients.lock() else {
        return;
    };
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
    for event_id in event_ids {
        let event = get_event_by_id(database_path, *event_id)?;
        if let Some(profs) = enabled_profiles {
            if !event.attribution.is_visible_in_ordinary_view(profs) {
                continue;
            }
        }
        let wire = state_event_to_wire(&event)?;
        server.publish(&wire)?;
    }
    Ok(())
}

pub fn state_event_to_wire(event: &EventRecord) -> Result<Value, LiveServerError> {
    let (category, event_type, before, after) = wire_change(event)?;

    let wire = json!({
        "protocol": "logiclab-statememory-event",
        "schema_version": 1,
        "event_id": format!("sm-{}", event.id),
        "revision": event.id,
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

    Some(json!({
        "is_repo": git.get("is_repo").and_then(Value::as_bool).unwrap_or(false),
        "branch": optional_string(git, "branch"),
        "head": optional_string(git, "head"),
        "last_commit_at": optional_string(git, "last_commit_at"),
        "remote": optional_string(git, "remote"),
        "dirty": git.get("dirty").and_then(Value::as_bool).unwrap_or(false),
    }))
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
    fn project_git_event_projects_without_internal_fields() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let before = json!({
            "name": "WorkbenchOS",
            "path": "/home/tester/Projects/WorkbenchOS",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "main",
                "head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "last_commit_at": "2026-08-19T18:59:00Z",
                "remote": "https://github.com/KurtusCobain/WorkbenchOS",
                "dirty": false
            },
            "secret_internal": "never-wire"
        });
        let after = json!({
            "name": "WorkbenchOS",
            "path": "/home/tester/Projects/WorkbenchOS",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "feature/test",
                "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://github.com/KurtusCobain/WorkbenchOS",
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
                subject: "WorkbenchOS",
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

        let wire = state_event_to_wire(&get_event_by_id(&database, event_id).unwrap()).unwrap();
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
            "subject": "WorkbenchOS",
            "confidence": "direct",
            "before": {
                "is_repo": true,
                "branch": "main",
                "head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "last_commit_at": "2026-08-19T18:59:00Z",
                "remote": "https://github.com/KurtusCobain/WorkbenchOS",
                "dirty": false
            },
            "after": {
                "is_repo": true,
                "branch": "feature/test",
                "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://github.com/KurtusCobain/WorkbenchOS",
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
            "subject": "WorkbenchOS",
            "confidence": "direct",
            "before": {
                "is_repo": true,
                "branch": "main",
                "head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "last_commit_at": "2026-08-19T18:59:00Z",
                "remote": "https://github.com/KurtusCobain/WorkbenchOS",
                "dirty": false
            },
            "after": {
                "is_repo": true,
                "branch": "feature/test",
                "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://github.com/KurtusCobain/WorkbenchOS",
                "dirty": false
            }
        });

        server.publish(&event).unwrap();
        assert_eq!(server.client_count(), 0);
    }
}
