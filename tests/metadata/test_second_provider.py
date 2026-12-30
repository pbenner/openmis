"""Independent declarative fixture and externally configured review authority."""

import hashlib
import json
import tarfile
from pathlib import Path

from bam_prepare.normalize import validate_structure

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "fixtures/metadata"


def test_independent_source_and_bundle_have_exact_counts_and_no_bam_dependency():
    source = json.loads((FIXTURES / "second-provider-source.json").read_text())
    bundle = json.loads((FIXTURES / "second-provider.bundle.json").read_text())
    validate_structure(bundle)
    assert bundle["inventory"]["method"] == "independent-declarative-source"
    assert bundle["dependencies"] == []
    assert "bam" not in bundle["package"]["id"].lower()
    definitions = bundle["definitions"]
    assert {t["ref"]["code"] for t in definitions["entityTypes"]} == {
        t["code"] for t in source["types"]
    }
    assert {p["ref"]["code"] for p in definitions["propertyDefinitions"]} == {
        p["code"] for t in source["types"] for p in t["properties"]
    }
    assert bundle["inventory"]["sourceCounts"]["declaredPropertyAssignments"] == sum(
        len(t["properties"]) for t in source["types"]
    )
    assert bundle["inventory"]["sourceCounts"]["vocabularyTerms"] == sum(
        len(v["terms"]) for v in source["vocabularies"]
    )
    assert all(
        m["source"]["path"] == "models/quality.json" for m in bundle["inventory"]["mappings"]
    )
    archive = FIXTURES / "second-provider-source.tar"
    assert bundle["provenance"]["sourceCommit"] is None
    assert (
        bundle["provenance"]["sourceArchiveDigest"]["value"]
        == hashlib.sha256(archive.read_bytes()).hexdigest()
    )
    with tarfile.open(archive) as package:
        assert package.getnames() == ["models/quality.json"]
        assert (
            package.extractfile("models/quality.json").read()
            == (FIXTURES / "second-provider-source.json").read_bytes()
        )
    properties = {p["ref"]["code"]: p for p in definitions["propertyDefinitions"]}
    assignments = {a["property"]["code"]: a for a in definitions["propertyAssignments"]}
    for type_ in source["types"]:
        for property_ in type_["properties"]:
            actual = properties[property_["code"]]
            assert actual["dataType"] == property_["data_type"]
            assert actual["label"]["default"] == property_["label"]
            assert assignments[property_["code"]]["required"] == property_["required"]


def test_baseline_and_review_policy_are_bound_outside_the_candidate():
    path = FIXTURES / "second-provider.bundle.json"
    bundle = json.loads(path.read_text())
    policies = json.loads((FIXTURES / "review-policies.json").read_text())
    assert policies["fixture_only"] is True
    provider = next(p for p in policies["providers"] if p["package_id"] == bundle["package"]["id"])
    assert provider["source_repository"] == bundle["provenance"]["sourceUri"]
    assert provider["baseline"]["bundle_sha256"] == hashlib.sha256(path.read_bytes()).hexdigest()
    assert (
        provider["baseline"]["source_sha256"]
        == hashlib.sha256((FIXTURES / "second-provider-source.json").read_bytes()).hexdigest()
    )
    authority = next(a for a in policies["authorities"] if a["id"] == provider["authority"])
    assert authority["repository"] == provider["source_repository"]
    assert authority["reviewer_requirement"] == "source-maintainer"
    assert policies["local_admin_may_substitute"] is False
    assert policies["all_affected_authorities_required"] is True
    assert len({p["authority"] for p in policies["providers"]}) == 2
    assert all("approval" not in key.lower() for key in bundle)
