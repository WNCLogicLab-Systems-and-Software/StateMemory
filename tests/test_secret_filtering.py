import copy
import json
from pathlib import Path

import pytest

from statememory.protocol import (
    MAX_BEAR_PROVENANCE_BYTES,
    ProtocolValidationError,
    validate_bear_provenance,
)

FIXTURE = Path(__file__).parents[1] / "docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"


def fixture_event():
    return json.loads(FIXTURE.read_text(encoding="utf-8"))


def test_bear_fixture_validates_to_typed_normalized_event():
    event = validate_bear_provenance(fixture_event())
    assert event.event_id == "bear-fixture-1"
    assert event.event_type == "profile.activated"
    assert event.details == {
        "previous_profile": "balanced",
        "profile": "performance",
        "activation": "manual",
    }


@pytest.mark.parametrize(
    "forbidden",
    [
        "password",
        "token",
        "api_key",
        "authorization",
        "cookie",
        "private_key",
        "prompt",
        "response",
        "stdout",
        "stderr",
        "transcript",
        "clipboard",
        "environment",
    ],
)
def test_secret_prone_and_unrestricted_detail_keys_are_rejected(forbidden):
    event = fixture_event()
    event["details"][forbidden] = "do-not-store"
    with pytest.raises(ProtocolValidationError) as error:
        validate_bear_provenance(event)
    assert error.value.code in {"forbidden_field", "unknown_detail_field"}


def test_unknown_event_type_and_wrong_origin_are_rejected():
    event = fixture_event()
    event["event_type"] = "debug.log"
    with pytest.raises(ProtocolValidationError) as error:
        validate_bear_provenance(event)
    assert error.value.code == "unsupported_bear_event_type"

    event = fixture_event()
    event["origin"] = "statememory"
    with pytest.raises(ProtocolValidationError) as error:
        validate_bear_provenance(event)
    assert error.value.code == "invalid_origin"


def test_bear_provenance_encoded_limit_is_enforced():
    event = fixture_event()
    event["details"]["profile"] = "x" * MAX_BEAR_PROVENANCE_BYTES
    with pytest.raises(ProtocolValidationError) as error:
        validate_bear_provenance(event)
    assert error.value.code == "bear_provenance_too_large"
