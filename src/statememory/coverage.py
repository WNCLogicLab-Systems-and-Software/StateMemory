"""Collector delivery and coverage-health metadata for StateMemory."""

from dataclasses import dataclass

DELIVERY_MODES = frozenset({"live_watched", "periodic"})
COVERAGE_STATUSES = frozenset({"healthy", "degraded", "unavailable"})


@dataclass(frozen=True)
class CoverageRecord:
    collector_id: str
    delivery_mode: str
    coverage_status: str
    last_success_at: str | None
    reason_code: str | None = None

    def __post_init__(self) -> None:
        if not self.collector_id:
            raise ValueError("collector_id must not be empty")
        if self.delivery_mode not in DELIVERY_MODES:
            raise ValueError(f"unsupported delivery_mode: {self.delivery_mode}")
        if self.coverage_status not in COVERAGE_STATUSES:
            raise ValueError(f"unsupported coverage_status: {self.coverage_status}")
        if self.reason_code is not None and not self.reason_code:
            raise ValueError("reason_code must be non-empty when provided")
