"""Dependency checks are separate from the future native compatibility scenarios."""

import pytest


@pytest.mark.integration
def test_native_reference_evidence_is_available(reference_manifest):
    assert reference_manifest["release"] == "7.0.0"
