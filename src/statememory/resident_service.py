"""Operational assembly for the local-only StateMemory resident observer."""

from __future__ import annotations

from datetime import datetime, timezone
import os
from pathlib import Path
import sqlite3
import threading

from statememory.bear_ingest import BearProvenanceServer
from statememory.bear_views import render_bear_views_safely
from statememory.config import ObserverConfig
from statememory.coverage import CoverageRecord
from statememory.database import (
    initialize_database,
    list_collector_coverage,
    put_collector_coverage,
)
from statememory.live_server import LiveEventServer
from statememory.resident_observer import ResidentObserver
from statememory.snapshot_export import publish_current_snapshot
from statememory.targeted_observation import run_targeted_observation


DEFAULT_RENDER_POLL_SECONDS = 1.0


def run_resident_service(
    config: ObserverConfig,
    *,
    stop_event: threading.Event | None = None,
    runtime_dir: Path | None = None,
    render_poll_seconds: float = DEFAULT_RENDER_POLL_SECONDS,
) -> None:
    """Run StateMemory's watcher and two local Unix sockets until stopped.

    This assembly is observation-only.  The live socket publishes already-durable
    StateMemory evidence; the provenance socket accepts only typed append-only
    BEAR provenance and exposes no StateMemory command surface.
    """
    if render_poll_seconds <= 0:
        raise ValueError("render_poll_seconds must be positive")

    stop = stop_event or threading.Event()
    resolved_runtime_dir = Path(runtime_dir or _default_runtime_dir()).expanduser()
    live_socket_path = resolved_runtime_dir / "live.sock"
    bear_socket_path = resolved_runtime_dir / "bear-provenance.sock"
    export_path = config.export_root / "current-v1.json"

    initialize_database(config.database_path)
    startup_observed_at = _utc_now()
    startup_collectors = ["projects"]
    if config.provenance.project_descriptors:
        startup_collectors.append("project-descriptors")
    if config.provenance.project_environments_enabled:
        startup_collectors.append("project-python-environments")
    if config.provenance.nvm_enabled:
        startup_collectors.append("nvm")
    if config.provenance.uv_enabled:
        startup_collectors.append("uv")
    if config.provenance.rustup_enabled:
        startup_collectors.append("rustup")

    for collector_key in startup_collectors:
        try:
            run_targeted_observation(
                config.database_path,
                collector_key,
                config,
                startup_observed_at,
            )
        except Exception:
            _mark_startup_reconciliation_failed(
                config.database_path,
                collector_key,
            )
            continue

    publish_current_snapshot(
        config.database_path,
        export_path,
        generated_at=startup_observed_at,
    )
    render_bear_views_safely(
        config.generated_root,
        config.database_path,
        observed_at=_utc_now(),
    )

    live_server = LiveEventServer(socket_path=live_socket_path)
    bear_server = BearProvenanceServer(
        database_path=config.database_path,
        socket_path=bear_socket_path,
    )
    observer = ResidentObserver(config, event_publisher=live_server.publish)
    render_thread: threading.Thread | None = None

    try:
        live_server.start()
        bear_server.start()
        render_thread = threading.Thread(
            target=_render_bear_changes,
            args=(config, stop, render_poll_seconds),
            name="statememory-bear-view-renderer",
            daemon=True,
        )
        render_thread.start()
        observer.run(stop)
    finally:
        stop.set()
        bear_server.close()
        live_server.close()
        if render_thread is not None and render_thread is not threading.current_thread():
            render_thread.join(timeout=max(1.0, render_poll_seconds * 2))



def _mark_startup_reconciliation_failed(
    database_path: Path,
    collector_key: str,
) -> None:
    existing = {
        record.collector_id: record
        for record in list_collector_coverage(database_path)
    }
    previous = existing.get(collector_key)

    put_collector_coverage(
        database_path,
        CoverageRecord(
            collector_id=collector_key,
            delivery_mode="live_watched",
            coverage_status="degraded",
            last_success_at=(
                previous.last_success_at
                if previous is not None
                else None
            ),
            reason_code="startup-reconciliation-failed",
        ),
    )


def _render_bear_changes(
    config: ObserverConfig,
    stop_event: threading.Event,
    poll_seconds: float,
) -> None:
    """Regenerate BEAR views after durable BEAR history advances.

    Polling the single MAX(id) value keeps Markdown rendering out of the ingest
    ACK path.  If rendering fails, the durable row remains committed and the
    same revision is retried on the next poll.
    """
    rendered_event_id = _latest_bear_event_id(config.database_path)
    while not stop_event.wait(poll_seconds):
        current_event_id = _latest_bear_event_id(config.database_path)
        if current_event_id == rendered_event_id:
            continue
        rendered = render_bear_views_safely(
            config.generated_root,
            config.database_path,
            observed_at=_utc_now(),
        )
        if rendered:
            rendered_event_id = current_event_id


def _latest_bear_event_id(database_path: Path) -> int:
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute(
            "SELECT COALESCE(MAX(id), 0) FROM events WHERE source = 'bear'"
        ).fetchone()
    finally:
        connection.close()
    return 0 if row is None else int(row[0])


def _default_runtime_dir() -> Path:
    configured = os.environ.get("XDG_RUNTIME_DIR", "").strip()
    if configured:
        return Path(configured) / "logiclab" / "statememory"
    return Path(f"/run/user/{os.geteuid()}") / "logiclab" / "statememory"


def _utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds").replace(
        "+00:00", "Z"
    )
