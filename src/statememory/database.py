"""SQLite persistence for LogicLab StateMemory."""

import sqlite3
from pathlib import Path


SCHEMA_VERSION = 1


def initialize_database(database_path: Path) -> None:
    """Create the StateMemory database and its initial schema."""
    database_path = Path(database_path)
    database_path.parent.mkdir(parents=True, exist_ok=True)

    connection = sqlite3.connect(database_path)

    try:
        connection.executescript(
            """
            CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS events (
                id INTEGER PRIMARY KEY,
                occurred_at TEXT NOT NULL,
                recorded_at TEXT NOT NULL,
                event_type TEXT NOT NULL,
                category TEXT NOT NULL,
                subject TEXT NOT NULL,
                source TEXT NOT NULL,
                observation_type TEXT NOT NULL,
                confidence TEXT NOT NULL,
                before_state TEXT,
                after_state TEXT,
                details TEXT
            );

            CREATE TABLE IF NOT EXISTS software_instances (
                id INTEGER PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS projects (
                id INTEGER PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS snapshots (
                id INTEGER PRIMARY KEY
            );
            """
        )

        existing_version = connection.execute(
            "SELECT version FROM schema_version LIMIT 1"
        ).fetchone()

        if existing_version is None:
            connection.execute(
                "INSERT INTO schema_version (version) VALUES (?)",
                (SCHEMA_VERSION,),
            )

        connection.commit()
    finally:
        connection.close()
