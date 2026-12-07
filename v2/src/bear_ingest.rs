use crate::authorization::{CollectionAuthorizer, CollectorId, SharedPolicyState};
use crate::ipc::{current_uid, ensure_secure_socket_parent, peer_credentials, remove_stale_socket};
use crate::protocol::{
    canonical_json_bytes, validate_bear_provenance, ProtocolValidationError, ValidatedBearEvent,
    MAX_ACK_BYTES, MAX_BEAR_PROVENANCE_BYTES,
};
use crate::storage::{
    get_event_by_source_event_id, record_external_event, NewExternalEvent, StorageError,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{json, Value};
use std::fmt;
use std::fs;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

#[derive(Debug)]
pub enum BearIngestError {
    Protocol(ProtocolValidationError),
    Storage(StorageError),
    IdentityConflict,
    Io(std::io::Error),
    Invalid(&'static str),
    Unauthorized(String),
}

impl fmt::Display for BearIngestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(error) => write!(formatter, "{error}"),
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::IdentityConflict => formatter.write_str("source_event_id_conflict"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::Unauthorized(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for BearIngestError {}

impl From<ProtocolValidationError> for BearIngestError {
    fn from(value: ProtocolValidationError) -> Self {
        Self::Protocol(value)
    }
}

impl From<StorageError> for BearIngestError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<std::io::Error> for BearIngestError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

pub fn persist_bear_event(
    database_path: &Path,
    event: &ValidatedBearEvent,
    recorded_at: &str,
) -> Result<crate::storage::ExternalEventPersistResult, BearIngestError> {
    let normalized = validate_bear_provenance(&event.to_wire())?;
    if let Some(existing) =
        get_event_by_source_event_id(database_path, "bear", &normalized.event_id)?
    {
        let expected_details = Value::Object(normalized.details.clone());
        if existing.occurred_at != normalized.occurred_at
            || existing.event_type != normalized.event_type
            || existing.category != normalized.category
            || existing.subject != normalized.subject
            || existing.source != "bear"
            || existing.details.as_ref() != Some(&expected_details)
        {
            return Err(BearIngestError::IdentityConflict);
        }
        return Ok(crate::storage::ExternalEventPersistResult {
            event_id: existing.id,
            inserted: false,
        });
    }

    let details = Value::Object(normalized.details.clone());
    record_external_event(
        database_path,
        NewExternalEvent {
            occurred_at: &normalized.occurred_at,
            recorded_at,
            event_type: &normalized.event_type,
            category: &normalized.category,
            subject: &normalized.subject,
            source: "bear",
            observation_type: "reported",
            confidence: "direct",
            source_event_id: &normalized.event_id,
            before_state: None,
            after_state: None,
            details: Some(&details),
        },
    )
    .map_err(BearIngestError::from)
}

pub fn make_ack(
    event_id: &str,
    status: &str,
    reason_code: Option<&str>,
) -> Result<Value, BearIngestError> {
    if !matches!(status, "persisted" | "duplicate" | "rejected") {
        return Err(BearIngestError::Invalid(
            "unsupported acknowledgment status",
        ));
    }
    if event_id.is_empty() || event_id.len() > 512 {
        return Err(BearIngestError::Invalid("invalid acknowledgment event_id"));
    }

    let mut ack = json!({
        "protocol": "bear-provenance-ack",
        "schema_version": 1,
        "event_id": event_id,
        "status": status,
    });

    if status == "rejected" {
        let code = reason_code.unwrap_or("rejected");
        if code.is_empty() || code.len() > 128 {
            return Err(BearIngestError::Invalid(
                "invalid acknowledgment reason_code",
            ));
        }
        ack["reason_code"] = Value::String(code.to_owned());
    }

    if canonical_json_bytes(&ack).len() + 1 > MAX_ACK_BYTES {
        return Err(BearIngestError::Invalid("ack_too_large"));
    }
    Ok(ack)
}

pub fn handle_bear_provenance_line_with_authorizer(
    database_path: &Path,
    line: &[u8],
    recorded_at: Option<&str>,
    reject_to_ack: bool,
    authorizer: &CollectionAuthorizer,
) -> Result<Option<Value>, BearIngestError> {
    if let Err(err) = authorizer.authorize(CollectorId::BearProvenanceIngest) {
        if !reject_to_ack {
            return Err(BearIngestError::Unauthorized(err.to_string()));
        }
        if line.len() > MAX_BEAR_PROVENANCE_BYTES + 1 {
            return reject_from_raw(None, "bear_provenance_too_large", true);
        }
        let payload = line.strip_suffix(b"\n").unwrap_or(line);
        if payload.is_empty() || payload.contains(&b'\n') {
            return reject_from_raw(None, "invalid_ndjson_frame", true);
        }
        let decoded: Value = match serde_json::from_slice(payload) {
            Ok(value) => value,
            Err(_) => return reject_from_raw(None, "malformed_json", true),
        };
        let event_id = decoded.get("event_id").and_then(Value::as_str);
        let reason = match err {
            crate::authorization::AuthorizationError::PolicyInvalid(_) => "policy_invalid",
            crate::authorization::AuthorizationError::ConsentRequired(_) => {
                "privacy_consent_required"
            }
            _ => "profile_disabled",
        };
        return reject_from_raw(event_id, reason, true);
    }

    handle_bear_provenance_line(database_path, line, recorded_at, reject_to_ack)
}

pub fn handle_bear_provenance_line(
    database_path: &Path,
    line: &[u8],
    recorded_at: Option<&str>,
    reject_to_ack: bool,
) -> Result<Option<Value>, BearIngestError> {
    if line.len() > MAX_BEAR_PROVENANCE_BYTES + 1 {
        return reject_from_raw(None, "bear_provenance_too_large", reject_to_ack);
    }

    let payload = line.strip_suffix(b"\n").unwrap_or(line);
    if payload.is_empty() || payload.contains(&b'\n') {
        return reject_from_raw(None, "invalid_ndjson_frame", reject_to_ack);
    }

    let decoded: Value = match serde_json::from_slice(payload) {
        Ok(value) => value,
        Err(_) => return reject_from_raw(None, "malformed_json", reject_to_ack),
    };
    if !decoded.is_object() {
        return reject_from_raw(None, "invalid_type", reject_to_ack);
    }

    let event_id = decoded.get("event_id").and_then(Value::as_str);
    let event = match validate_bear_provenance(&decoded) {
        Ok(event) => event,
        Err(error) => return reject_from_raw(event_id, error.code, reject_to_ack),
    };

    let generated_recorded_at;
    let effective_recorded_at = match recorded_at {
        Some(value) => value,
        None => {
            generated_recorded_at = utc_now();
            &generated_recorded_at
        }
    };

    let result = match persist_bear_event(database_path, &event, effective_recorded_at) {
        Ok(result) => result,
        Err(BearIngestError::IdentityConflict) => {
            return reject_from_raw(
                Some(&event.event_id),
                "source_event_id_conflict",
                reject_to_ack,
            )
        }
        Err(error) => return Err(error),
    };

    Ok(Some(make_ack(
        &event.event_id,
        if result.inserted {
            "persisted"
        } else {
            "duplicate"
        },
        None,
    )?))
}

fn reject_from_raw(
    event_id: Option<&str>,
    reason_code: &'static str,
    reject_to_ack: bool,
) -> Result<Option<Value>, BearIngestError> {
    if !reject_to_ack {
        if reason_code == "source_event_id_conflict" {
            return Err(BearIngestError::IdentityConflict);
        }
        return Err(BearIngestError::Protocol(ProtocolValidationError {
            code: reason_code,
            field: None,
        }));
    }

    match event_id {
        Some(event_id) => Ok(Some(make_ack(event_id, "rejected", Some(reason_code))?)),
        None => Ok(None),
    }
}

fn utc_now() -> String {
    let now: DateTime<Utc> = SystemTime::now().into();
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub struct BearProvenanceServer {
    database_path: PathBuf,
    socket_path: PathBuf,
    policy: Option<Arc<SharedPolicyState>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl BearProvenanceServer {
    pub fn new(database_path: impl Into<PathBuf>, socket_path: impl Into<PathBuf>) -> Self {
        Self {
            database_path: database_path.into(),
            socket_path: socket_path.into(),
            policy: None,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    pub fn with_policy(
        database_path: impl Into<PathBuf>,
        socket_path: impl Into<PathBuf>,
        policy: Arc<SharedPolicyState>,
    ) -> Self {
        Self {
            database_path: database_path.into(),
            socket_path: socket_path.into(),
            policy: Some(policy),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    pub fn start(&mut self) -> Result<(), BearIngestError> {
        if self.thread.is_some() {
            return Ok(());
        }

        ensure_secure_socket_parent(&self.socket_path)
            .map_err(|_| BearIngestError::Invalid("runtime_directory_invalid"))?;
        remove_stale_socket(&self.socket_path)
            .map_err(|_| BearIngestError::Invalid("socket_path_invalid"))?;

        let listener = UnixListener::bind(&self.socket_path)?;
        fs::set_permissions(&self.socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let database_path = self.database_path.clone();
        let policy = self.policy.clone();
        let stop = Arc::clone(&self.stop);
        stop.store(false, Ordering::Release);

        self.thread = Some(thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let credentials = match peer_credentials(&stream) {
                            Ok(credentials) => credentials,
                            Err(_) => continue,
                        };
                        if credentials.uid != current_uid() {
                            continue;
                        }

                        let database_path = database_path.clone();
                        let policy = policy.clone();
                        let stop = Arc::clone(&stop);
                        thread::spawn(move || {
                            let _ = handle_client(stream, &database_path, policy.as_deref(), &stop);
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        poll_listener(&listener, 100);
                    }
                    Err(_) => break,
                }
            }
        }));

        Ok(())
    }

    pub fn close(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for BearProvenanceServer {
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

fn handle_client(
    mut stream: UnixStream,
    database_path: &Path,
    policy: Option<&SharedPolicyState>,
    stop: &AtomicBool,
) -> Result<(), BearIngestError> {
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];

    while !stop.load(Ordering::Acquire) {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(error) => return Err(BearIngestError::Io(error)),
        }

        if buffer.len() > MAX_BEAR_PROVENANCE_BYTES + 1 && !buffer.contains(&b'\n') {
            return Ok(());
        }

        while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = buffer.drain(..=position).collect();
            let ack = if let Some(policy_state) = policy {
                policy_state.reload_if_changed();
                match policy_state.authorizer() {
                    Ok(auth) => handle_bear_provenance_line_with_authorizer(
                        database_path,
                        &line,
                        None,
                        true,
                        &auth,
                    )?,
                    Err(_) => {
                        let event_id_owned = line
                            .strip_suffix(b"\n")
                            .or(Some(line.as_slice()))
                            .and_then(|s| serde_json::from_slice::<Value>(s).ok())
                            .and_then(|v| {
                                v.get("event_id")
                                    .and_then(Value::as_str)
                                    .map(ToOwned::to_owned)
                            });
                        reject_from_raw(event_id_owned.as_deref(), "profile_disabled", true)?
                    }
                }
            } else {
                handle_bear_provenance_line(database_path, &line, None, true)?
            };
            let Some(ack) = ack else {
                continue;
            };
            let mut encoded = canonical_json_bytes(&ack);
            encoded.push(b'\n');
            if encoded.len() > MAX_ACK_BYTES {
                return Ok(());
            }
            stream.write_all(&encoded)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::initialize_database;
    use rusqlite::Connection;
    use tempfile::tempdir;

    fn fixture_line() -> &'static [u8] {
        include_bytes!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"
        )
    }

    fn application_launch_fixture_line() -> &'static [u8] {
        include_bytes!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-application-launch-valid.ndjson"
        )
    }

    fn game_launch_fixture_line() -> &'static [u8] {
        include_bytes!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-game-launch-valid.ndjson"
        )
    }

    fn window_focus_fixture_line() -> &'static [u8] {
        include_bytes!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-window-focus-valid.ndjson"
        )
    }

    fn event_count(database_path: &Path) -> i64 {
        let connection = Connection::open(database_path).unwrap();
        connection
            .query_row(
                "SELECT COUNT(*) FROM events WHERE source = 'bear'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn rejection_fixture() -> Value {
        serde_json::from_slice(include_bytes!("../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-user-action-rejected-valid.ndjson")).unwrap()
    }

    #[test]
    fn user_action_rejection_persists_idempotently_with_exact_bounded_fields() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        for (index, action) in ["application.launch", "window.focus", "unsupported"]
            .iter()
            .enumerate()
        {
            let mut event = rejection_fixture();
            event["event_id"] = json!(format!("bear-rejection-{index}"));
            event["subject"] = json!(action);
            event["details"]["action"] = json!(action);
            let line = canonical_json_bytes(&event);
            let first =
                handle_bear_provenance_line(&database, &line, Some("2026-10-06T12:00:01Z"), false)
                    .unwrap()
                    .unwrap();
            let duplicate =
                handle_bear_provenance_line(&database, &line, Some("2026-10-06T12:00:02Z"), false)
                    .unwrap()
                    .unwrap();
            assert_eq!(first["status"], "persisted");
            assert_eq!(duplicate["status"], "duplicate");
            assert_eq!(first["event_id"], event["event_id"]);
            assert_eq!(duplicate["event_id"], first["event_id"]);
            let stored = get_event_by_source_event_id(
                &database,
                "bear",
                event["event_id"].as_str().unwrap(),
            )
            .unwrap()
            .unwrap();
            assert_eq!(stored.category, "user-action");
            assert_eq!(stored.event_type, "user_action.rejected");
            assert_eq!(stored.subject, *action);
            assert_eq!(
                stored.details,
                Some(
                    json!({"action": action, "outcome": "rejected", "reason_code": "application_id_mismatch"})
                )
            );
        }
        assert_eq!(event_count(&database), 3);
    }

    #[test]
    fn user_action_rejection_accepts_every_exact_pre_effect_reason() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        for reason in [
            "boottime_unavailable",
            "stale_request",
            "future_request",
            "request_predates_process",
            "replayed_request",
            "invalid_user_intent",
            "requester_identity_unavailable",
            "requester_policy_unconfigured",
            "requester_not_trusted",
            "application_adapter_unavailable",
            "application_adapter_malformed",
            "application_adapter_failed",
            "application_id_mismatch",
            "application_ineligible",
            "stale_target",
            "window_id_mismatch",
            "window_ineligible",
            "context_change_required",
            "context_changed_unexpectedly",
            "window_adapter_unavailable",
            "window_adapter_malformed",
            "window_adapter_failed",
            "operation_invariant_failed",
        ] {
            let mut event = rejection_fixture();
            event["event_id"] = json!(format!("bear-rejection-{reason}"));
            event["details"]["reason_code"] = json!(reason);
            assert_eq!(
                handle_bear_provenance_line(
                    &database,
                    &canonical_json_bytes(&event),
                    Some("2026-10-06T12:00:01Z"),
                    false
                )
                .unwrap()
                .unwrap()["status"],
                "persisted"
            );
        }
        assert_eq!(event_count(&database), 23);
    }

    #[test]
    fn user_action_rejection_invalid_or_private_payloads_never_persist() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        let fixture = rejection_fixture();
        let mut invalid = Vec::new();
        for action in [
            "",
            "application.launch /private/program",
            "game.launch",
            "APPLICATION.LAUNCH",
            "unsupported\nSECRET",
            "/private/program",
        ] {
            let mut event = fixture.clone();
            event["subject"] = json!(action);
            event["details"]["action"] = json!(action);
            invalid.push(event);
        }
        for reason in [
            "",
            "arbitrary_reason",
            "SECRET=value",
            "invalid_user_intent\nRAW_TURN",
            "application_launch_failed",
            "/private/program",
        ] {
            let mut event = fixture.clone();
            event["details"]["reason_code"] = json!(reason);
            invalid.push(event);
        }
        for outcome in ["", "succeeded", "failed", "rejected\nSECRET"] {
            let mut event = fixture.clone();
            event["details"]["outcome"] = json!(outcome);
            invalid.push(event);
        }
        for field in ["action", "outcome", "reason_code"] {
            for value in [
                Value::Null,
                json!(42),
                json!(["SECRET"]),
                json!({"raw_turn":"SECRET"}),
            ] {
                let mut event = fixture.clone();
                event["details"][field] = value;
                invalid.push(event);
            }
            let mut event = fixture.clone();
            event["details"].as_object_mut().unwrap().remove(field);
            invalid.push(event);
        }
        let mut mismatch = fixture.clone();
        mismatch["subject"] = json!("window.focus");
        invalid.push(mismatch);
        let mut private_subject = fixture.clone();
        private_subject["subject"] = json!("/private/program SECRET=hidden");
        invalid.push(private_subject);
        let mut category = fixture.clone();
        category["category"] = json!("runtime");
        invalid.push(category);
        for key in [
            "password",
            "token",
            "api_key",
            "original_user_turn",
            "raw_turn",
            "path",
            "executable",
            "command",
            "environment",
            "argv",
            "requester",
            "requester_evidence",
            "arbitrary",
        ] {
            for at_root in [false, true] {
                let mut event = fixture.clone();
                if at_root {
                    event[key] = json!("PRIVATE_RAW_TURN /private/program SECRET=hidden");
                } else {
                    event["details"][key] =
                        json!("PRIVATE_RAW_TURN /private/program SECRET=hidden");
                }
                invalid.push(event);
            }
        }
        for event in invalid {
            let ack = handle_bear_provenance_line(
                &database,
                &canonical_json_bytes(&event),
                Some("2026-10-06T12:00:01Z"),
                true,
            )
            .unwrap()
            .unwrap();
            assert_eq!(ack["status"], "rejected", "{event}");
            assert_eq!(
                event_count(&database),
                0,
                "invalid packet persisted: {event}"
            );
        }
    }

    #[test]
    fn user_action_rejection_changed_content_conflicts_without_overwriting() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        let mut event = rejection_fixture();
        handle_bear_provenance_line(
            &database,
            &canonical_json_bytes(&event),
            Some("2026-10-06T12:00:01Z"),
            false,
        )
        .unwrap();
        event["details"]["reason_code"] = json!("invalid_user_intent");
        let ack = handle_bear_provenance_line(
            &database,
            &canonical_json_bytes(&event),
            Some("2026-10-06T12:00:02Z"),
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(ack["status"], "rejected");
        assert_eq!(ack["reason_code"], "source_event_id_conflict");
        assert_eq!(event_count(&database), 1);
        let stored =
            get_event_by_source_event_id(&database, "bear", event["event_id"].as_str().unwrap())
                .unwrap()
                .unwrap();
        assert_eq!(
            stored.details.unwrap()["reason_code"],
            "application_id_mismatch"
        );
    }

    #[test]
    fn handle_line_persists_then_returns_duplicate_ack() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let first = handle_bear_provenance_line(
            &database,
            fixture_line(),
            Some("2026-08-19T19:00:03Z"),
            false,
        )
        .unwrap()
        .unwrap();
        let second = handle_bear_provenance_line(
            &database,
            fixture_line(),
            Some("2026-08-19T19:00:04Z"),
            false,
        )
        .unwrap()
        .unwrap();

        assert_eq!(first["status"], "persisted");
        assert_eq!(second["status"], "duplicate");
        assert_eq!(event_count(&database), 1);
    }

    #[test]
    fn user_action_fixtures_persist_idempotently_and_preserve_app_id() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        for line in [
            application_launch_fixture_line(),
            game_launch_fixture_line(),
        ] {
            let first =
                handle_bear_provenance_line(&database, line, Some("2026-08-21T04:01:00Z"), false)
                    .unwrap()
                    .unwrap();
            let duplicate =
                handle_bear_provenance_line(&database, line, Some("2026-08-21T04:01:01Z"), false)
                    .unwrap()
                    .unwrap();
            assert_eq!(first["status"], "persisted");
            assert_eq!(duplicate["status"], "duplicate");
            assert_eq!(first["event_id"], duplicate["event_id"]);
        }

        let connection = Connection::open(&database).unwrap();
        let details: String = connection
            .query_row(
                "SELECT details FROM events WHERE source = 'bear' AND source_event_id = ?",
                ["bear-fixture-game-launch-1"],
                |row| row.get(0),
            )
            .unwrap();
        let details: Value = serde_json::from_str(&details).unwrap();
        assert_eq!(details["app_id"], 489830);
        assert!(details.get("appid").is_none());
        assert_eq!(event_count(&database), 2);
    }

    #[test]
    fn window_focus_persists_idempotently_and_preserves_bounded_details() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let first = handle_bear_provenance_line(
            &database,
            window_focus_fixture_line(),
            Some("2026-09-24T23:00:01Z"),
            false,
        )
        .unwrap()
        .unwrap();
        let duplicate = handle_bear_provenance_line(
            &database,
            window_focus_fixture_line(),
            Some("2026-09-24T23:00:02Z"),
            false,
        )
        .unwrap()
        .unwrap();

        assert_eq!(first["status"], "persisted");
        assert_eq!(duplicate["status"], "duplicate");
        assert_eq!(first["event_id"], "bear-window-focus-fixture-1");
        assert_eq!(duplicate["event_id"], first["event_id"]);
        assert_eq!(event_count(&database), 1);

        let connection = Connection::open(&database).unwrap();
        let (
            event_type,
            category,
            subject,
            source,
            observation_type,
            confidence,
            details,
        ): (String, String, String, String, String, String, String) = connection
            .query_row(
                "SELECT event_type, category, subject, source, observation_type, confidence, details \
                 FROM events WHERE source_event_id = ?",
                ["bear-window-focus-fixture-1"],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .unwrap();

        assert_eq!(event_type, "window.focus");
        assert_eq!(category, "user-action");
        assert_eq!(subject, "org.kde.konsole");
        assert_eq!(source, "bear");
        assert_eq!(observation_type, "reported");
        assert_eq!(confidence, "direct");

        let details: Value = serde_json::from_str(&details).unwrap();
        assert_eq!(
            details,
            json!({
                "application": "org.kde.konsole",
                "authority": "explicit-user-request",
                "outcome": "succeeded",
                "window_id": "12345678-1234-1234-1234-123456789abc"
            })
        );

        let mut conflicting: Value = serde_json::from_slice(window_focus_fixture_line()).unwrap();
        conflicting["details"]["window_id"] =
            Value::String("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_owned());
        let mut line = canonical_json_bytes(&conflicting);
        line.push(b'\n');

        let error =
            handle_bear_provenance_line(&database, &line, Some("2026-09-24T23:00:03Z"), false)
                .unwrap_err();
        assert!(matches!(error, BearIngestError::IdentityConflict));
        assert_eq!(event_count(&database), 1);
    }

    #[test]
    fn user_action_reused_event_id_with_changed_content_conflicts() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        handle_bear_provenance_line(
            &database,
            application_launch_fixture_line(),
            Some("2026-08-21T04:01:00Z"),
            false,
        )
        .unwrap();

        let mut event: Value = serde_json::from_slice(application_launch_fixture_line()).unwrap();
        event["details"]["outcome"] = Value::String("failed".to_owned());
        let mut line = canonical_json_bytes(&event);
        line.push(b'\n');

        let error =
            handle_bear_provenance_line(&database, &line, Some("2026-08-21T04:01:02Z"), false)
                .unwrap_err();
        assert!(matches!(error, BearIngestError::IdentityConflict));
        assert_eq!(event_count(&database), 1);
    }

    #[test]
    fn rejected_secret_never_persists() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let mut event: Value = serde_json::from_slice(fixture_line()).unwrap();
        event["details"]["prompt"] = Value::String("secret".to_owned());
        let mut line = canonical_json_bytes(&event);
        line.push(b'\n');

        let ack = handle_bear_provenance_line(&database, &line, Some("2026-08-19T19:00:03Z"), true)
            .unwrap()
            .unwrap();

        assert_eq!(ack["status"], "rejected");
        assert_eq!(event_count(&database), 0);
    }

    #[test]
    fn reused_event_id_with_different_content_is_rejected() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        handle_bear_provenance_line(
            &database,
            fixture_line(),
            Some("2026-08-19T19:00:03Z"),
            false,
        )
        .unwrap();

        let mut event: Value = serde_json::from_slice(fixture_line()).unwrap();
        event["details"]["profile"] = Value::String("balanced".to_owned());
        let mut line = canonical_json_bytes(&event);
        line.push(b'\n');

        let error =
            handle_bear_provenance_line(&database, &line, Some("2026-08-19T19:00:04Z"), false)
                .unwrap_err();

        assert!(matches!(error, BearIngestError::IdentityConflict));
        assert_eq!(event_count(&database), 1);
    }

    #[test]
    fn ack_is_bounded_and_reason_only_exists_for_rejection() {
        let persisted = make_ack("bear-1", "persisted", None).unwrap();
        let rejected = make_ack("bear-1", "rejected", Some("invalid_origin")).unwrap();
        assert!(persisted.get("reason_code").is_none());
        assert_eq!(rejected["reason_code"], "invalid_origin");
        assert!(canonical_json_bytes(&rejected).len() < MAX_ACK_BYTES);
    }
}
