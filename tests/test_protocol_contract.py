import copy
import json
from pathlib import Path

import pytest

from statememory.protocol import (
    MAX_LIVE_EVENT_BYTES,
    ProtocolValidationError,
    validate_live_event,
    validate_snapshot,
)

FIXTURES = Path(__file__).parents[1] / "docs/superpowers/fixtures/statememory-bear-v1"


def load_json(name: str) -> dict:
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))


def test_schema1_snapshot_fixture_is_accepted():
    snapshot = load_json("snapshot-valid.json")
    assert validate_snapshot(snapshot)["revision"] == 42


def test_schema2_snapshot_fixture_is_rejected_as_incompatible():
    with pytest.raises(ProtocolValidationError) as error:
        validate_snapshot(load_json("schema2-invalid.json"))
    assert error.value.code == "incompatible_schema"


def test_snapshot_requires_correct_protocol_and_required_fields():
    snapshot = load_json("snapshot-valid.json")
    wrong = copy.deepcopy(snapshot)
    wrong["protocol"] = "wrong"
    with pytest.raises(ProtocolValidationError) as error:
        validate_snapshot(wrong)
    assert error.value.code == "invalid_protocol"

    missing = copy.deepcopy(snapshot)
    del missing["revision"]
    with pytest.raises(ProtocolValidationError) as error:
        validate_snapshot(missing)
    assert error.value.code == "missing_field"


def test_snapshot_rejects_invalid_delivery_or_coverage_enums():
    snapshot = load_json("snapshot-valid.json")
    invalid_delivery = copy.deepcopy(snapshot)
    invalid_delivery["coverage"]["git"]["delivery_mode"] = "degraded"
    with pytest.raises(ProtocolValidationError) as error:
        validate_snapshot(invalid_delivery)
    assert error.value.code == "invalid_delivery_mode"

    invalid_status = copy.deepcopy(snapshot)
    invalid_status["coverage"]["git"]["coverage_status"] = "current"
    with pytest.raises(ProtocolValidationError) as error:
        validate_snapshot(invalid_status)
    assert error.value.code == "invalid_coverage_status"


def test_live_event_fixture_is_accepted_and_wrong_origin_is_rejected():
    line = (FIXTURES / "live-event-valid.ndjson").read_bytes()
    event = json.loads(line)
    assert validate_live_event(event)["event_id"] == "sm-43"

    event["origin"] = "bear"
    with pytest.raises(ProtocolValidationError) as error:
        validate_live_event(event)
    assert error.value.code == "invalid_origin"


def test_live_event_encoded_limit_is_enforced():
    event = json.loads((FIXTURES / "live-event-valid.ndjson").read_text(encoding="utf-8"))
    event["after"]["branch"] = "x" * MAX_LIVE_EVENT_BYTES
    with pytest.raises(ProtocolValidationError) as error:
        validate_live_event(event)
    assert error.value.code == "live_event_too_large"
