"""Identity checks for the selected patched 7.0.0 native behavioral reference.

These are prerequisite observations, not compatibility qualification. Deployment
roots come from the fixture; relative library layouts belong to this version.
"""

import json
from datetime import UTC, datetime

from native_fixture import digest

LIBRARIES = {
    "as": (
        "as",
        "servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib/server-application-server-7.0.0+1782999440.jar",
    ),
    "dss_as": (
        "dss",
        "servers/datastore_server/lib/server-application-server-7.0.0+1782999440.jar",
    ),
    "dss": ("dss", "servers/datastore_server/lib/server-original-data-store-7.0.0+1782999440.jar"),
    "afs": ("afs", "servers/afs-server/lib/server-data-store.jar"),
}


def authorization_policy(reference):
    path = reference.root / "installed/servers/openBIS-server/jetty/etc/service.properties"
    values = {}
    for line in path.read_text().splitlines():
        if "=" in line and not line.lstrip().startswith(("#", "!")):
            key, value = line.split("=", 1)
            values[key.strip()] = value.strip()
    enabled = values.get("authorization.project-level.enabled")
    if (
        enabled not in ("true", "false")
        or values.get("authorization.project-level.users") != ".*"
        or values.get("authorization-component-factory") != "active-authorization"
    ):
        # AuthorizationConfigFacade additionally applies a Java regex to each
        # username. This fixture profile qualifies only its explicit all-user
        # pattern. Never treat another Java pattern as the global bool alone.
        raise ValueError("Unqualified native authorization configuration")
    return {
        "project_level_authorization": enabled == "true",
        "project_users": ".*",
        "configuration_sha256": digest(path),
    }


def verify_installed_reference(reference, profile, patch):
    if (
        not isinstance(patch, dict)
        or patch.get("format") != "openmis.local-openbis-patch/1"
        or patch.get("patch_id") != "openbis-7.0.0-openmis-null-array-history-1"
        or profile.get("release") != "7.0.0"
        or patch.get("upstream_release") != "7.0.0"
        or not profile.get("id", "").startswith(patch["patch_id"] + "-")
        or patch.get("release_bundle_sha256") != reference.runtime["release_bundle_sha256"]
        or patch.get("upstream_server_sha256") != reference.runtime["server_jar"]["sha256"]
        or profile["artifacts"]["bundle_sha256"] != patch["release_bundle_sha256"]
        or profile["artifacts"]["server_sha256"] != patch.get("patched_server_sha256")
        or profile["required_services"]["as"] != patch.get("patched_server_sha256")
    ):
        raise ValueError("Missing or mismatched patched native reference identity")
    observations = {}
    workers = {}
    for label, (family, relative) in LIBRARIES.items():
        expected = profile["required_services"]["as" if label == "dss_as" else label]
        path = reference.root / "installed" / relative
        if not path.is_file() or path.resolve() != path or digest(path) != expected:
            raise ValueError(f"Missing, redirected or mismatched native library: {label}")
        if family not in workers:
            # Select fields explicitly; full inspect includes runtime configuration
            # that does not belong in public acceptance evidence.
            workers[family] = json.loads(
                reference.engine(
                    [
                        "inspect",
                        "--format",
                        '{"Id":{{json .ID}},"Image":{{json .Image}},"State":{{json .State}}}',
                        f"{reference.prefix}-{family}",
                    ]
                ).stdout
            )
        worker = workers[family]
        started = datetime.fromisoformat(worker["State"]["StartedAt"])
        if (
            worker["State"]["Running"] is not True
            or started <= datetime.fromtimestamp(path.stat().st_mtime, UTC)
            or worker["Image"].removeprefix("sha256:") != reference.runtime["java"]["image_id"]
        ):
            raise ValueError(
                f"Native worker must run the pinned image after library installation: {label}"
            )
        container_path = reference.mount + "/installed/" + relative
        actual = reference.execute(family, ["sha256sum", container_path]).stdout.split()[0]
        if actual != expected:
            raise ValueError(f"Worker has a different native library binding: {label}")
        observations[label] = {
            "relative_path": "installed/" + relative,
            "sha256": actual,
            "worker_id": worker["Id"],
            "worker_started_at": worker["State"]["StartedAt"],
            "image": worker["Image"],
        }
    return {
        "patch_id": patch["patch_id"],
        "profile_id": profile["id"],
        "server_sha256": patch["patched_server_sha256"],
        "release_bundle_sha256": patch["release_bundle_sha256"],
        "libraries": observations,
        "compatibility_certified": False,
    }
