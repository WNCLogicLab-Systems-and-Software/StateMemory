"""Shared Obsidian Markdown helpers for StateMemory-generated views."""

from __future__ import annotations


def wikilink(target: str, label: str | None = None, *, table: bool = False) -> str:
    """Render an Obsidian wikilink that is safe in its Markdown context."""
    if label is None:
        return f"[[{target}]]"
    separator = r"\|" if table else "|"
    return f"[[{target}{separator}{label}]]"
