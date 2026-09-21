use std::fmt;

pub const DELIVERY_MODES: &[&str] = &["live_watched", "periodic"];
pub const COVERAGE_STATUSES: &[&str] = &["healthy", "degraded", "unavailable"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    LiveWatched,
    Periodic,
}

impl DeliveryMode {
    pub fn parse(value: &str) -> Result<Self, CoverageError> {
        match value {
            "live_watched" => Ok(Self::LiveWatched),
            "periodic" => Ok(Self::Periodic),
            _ => Err(CoverageError::UnsupportedDeliveryMode(value.to_owned())),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LiveWatched => "live_watched",
            Self::Periodic => "periodic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverageStatus {
    Healthy,
    Degraded,
    Unavailable,
}

impl CoverageStatus {
    pub fn parse(value: &str) -> Result<Self, CoverageError> {
        match value {
            "healthy" => Ok(Self::Healthy),
            "degraded" => Ok(Self::Degraded),
            "unavailable" => Ok(Self::Unavailable),
            _ => Err(CoverageError::UnsupportedCoverageStatus(value.to_owned())),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageRecord {
    pub collector_id: String,
    pub delivery_mode: DeliveryMode,
    pub coverage_status: CoverageStatus,
    pub last_success_at: Option<String>,
    pub reason_code: Option<String>,
}

impl CoverageRecord {
    pub fn new(
        collector_id: impl Into<String>,
        delivery_mode: DeliveryMode,
        coverage_status: CoverageStatus,
        last_success_at: Option<String>,
        reason_code: Option<String>,
    ) -> Result<Self, CoverageError> {
        let collector_id = collector_id.into();
        if collector_id.is_empty() {
            return Err(CoverageError::EmptyCollectorId);
        }
        if matches!(reason_code.as_deref(), Some("")) {
            return Err(CoverageError::EmptyReasonCode);
        }
        Ok(Self {
            collector_id,
            delivery_mode,
            coverage_status,
            last_success_at,
            reason_code,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageError {
    EmptyCollectorId,
    EmptyReasonCode,
    UnsupportedDeliveryMode(String),
    UnsupportedCoverageStatus(String),
}

impl fmt::Display for CoverageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCollectorId => formatter.write_str("collector_id must not be empty"),
            Self::EmptyReasonCode => {
                formatter.write_str("reason_code must be non-empty when provided")
            }
            Self::UnsupportedDeliveryMode(value) => {
                write!(formatter, "unsupported delivery_mode: {value}")
            }
            Self::UnsupportedCoverageStatus(value) => {
                write!(formatter, "unsupported coverage_status: {value}")
            }
        }
    }
}

impl std::error::Error for CoverageError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_enums_are_exact() {
        assert_eq!(DELIVERY_MODES, &["live_watched", "periodic"]);
        assert_eq!(COVERAGE_STATUSES, &["healthy", "degraded", "unavailable"]);
    }

    #[test]
    fn rejects_unknown_delivery_and_coverage_values() {
        assert!(DeliveryMode::parse("degraded").is_err());
        assert!(CoverageStatus::parse("current").is_err());
    }

    #[test]
    fn validates_non_empty_identity_fields() {
        assert!(CoverageRecord::new(
            "",
            DeliveryMode::Periodic,
            CoverageStatus::Healthy,
            None,
            None,
        )
        .is_err());
        assert!(CoverageRecord::new(
            "git",
            DeliveryMode::Periodic,
            CoverageStatus::Degraded,
            None,
            Some(String::new()),
        )
        .is_err());
    }
}
