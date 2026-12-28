"""Capture read-only storage and auxiliary catalog facts from the private fixture."""

import argparse
import json
from pathlib import Path

from native_fixture import Fixture, load_config, write_json
from native_validation import digest
from native_validation_api import absolute

QUERIES = {
    "stores": ("openbis_prod", "SELECT code,uuid FROM data_stores ORDER BY id"),
    "physical": (
        "openbis_prod",
        "SELECT d.code,d.afs_data,d.del_id,e.location,e.share_id,e.status,l.code AS locator,v.code AS format,ds.code AS store,ds.uuid FROM data_all d JOIN external_data e ON e.id=d.id JOIN data_stores ds ON ds.id=d.dast_id JOIN locator_types l ON l.id=e.loty_id JOIN controlled_vocabulary_terms v ON v.id=e.cvte_id_stor_fmt ORDER BY d.id",
    ),
    "indexed_datasets": ("pathinfo_prod", "SELECT * FROM data_sets ORDER BY id"),
    "indexed_files": ("pathinfo_prod", "SELECT * FROM data_set_files ORDER BY id"),
    "messages": (
        "messages_prod",
        "SELECT id,type,description,meta_data,process_id,creation_timestamp,consumption_timestamp FROM messages ORDER BY id",
    ),
    "consumers": (
        "messages_prod",
        "SELECT consumer_id,last_seen_message_id FROM last_seen_messages ORDER BY consumer_id",
    ),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "seed-profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    args = parser.parse_args()
    reference = Fixture(load_config(absolute(args.reference_config)))
    seed = json.loads(absolute(args.seed_profile).read_text())
    output = absolute(args.output)
    if seed.get("release") != "7.0.0" or seed.get("profile") != "acceptance":
        raise ValueError("Pinned private acceptance fixture required")
    if (
        output.exists()
        or output.is_relative_to(reference.root)
        or reference.root.is_relative_to(output)
    ):
        raise ValueError("Fresh nonoverlapping evidence root required")
    output.mkdir(mode=0o700)
    source = Path(__file__)
    (output / source.name).write_bytes(source.read_bytes())
    library = (
        reference.root
        / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib/lib-openbis-messages.jar"
    )
    inventory = json.loads(reference.config["pack_inventory"].read_text())
    found = [item for item in inventory if item["target"].endswith("/lib-openbis-messages.jar")]
    if not found or any(item["sha256"] != digest(library) for item in found):
        raise ValueError("Native message library differs from the release inventory")
    manifest = {
        "format": "openmis.native-storage-observations/1",
        "source_artifact": str(output / source.name),
        "source_sha256": digest(source),
        "message_library_sha256": digest(library),
        "seed_sha256": digest(absolute(args.seed_profile)),
        "compatibility_certified": False,
        "complete": False,
    }
    write_json(output / "manifest.json", manifest)
    observed = {}
    for label, (database, query) in QUERIES.items():
        rows = reference.rows(database, query + " LIMIT 4097")
        if len(rows) > 4096:
            raise ValueError("Fixture storage observation exceeds its row budget")
        observed[label] = rows
    write_json(output / "observations.json", reference.sanitize(observed))
    manifest.update(complete=True, observations_sha256=digest(output / "observations.json"))
    write_json(output / "manifest.json", manifest)
    print(f"Read-only native storage observations saved: {output}")


if __name__ == "__main__":
    main()
