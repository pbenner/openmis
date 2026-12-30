-- OpenMIS-only annotations and named snapshot groups. Native tables and file
-- sidecars are unchanged. Only the publisher exposes an accepted intent.
CREATE TABLE openmis_control.file_extension_intent (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=8388608)
);
CREATE TABLE openmis_control.file_annotation_event (
    operation_id text PRIMARY KEY REFERENCES openmis_control.file_extension_intent(operation_id),
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    file_id text NOT NULL CHECK(octet_length(file_id) BETWEEN 1 AND 512),
    owner_kind text NOT NULL CHECK(owner_kind IN ('objects','collections')),
    owner_id text NOT NULL CHECK(octet_length(owner_id) BETWEEN 1 AND 512),
    previous_revision text REFERENCES openmis_control.file_annotation_event(operation_id),
    content jsonb NOT NULL CHECK(jsonb_typeof(content)='object' AND octet_length(content::text)<=262144),
    actor_id text NOT NULL,
    modified_at timestamptz NOT NULL,
    UNIQUE(installation_id,file_id,operation_id)
);
CREATE TABLE openmis_control.file_annotation_head (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    file_id text NOT NULL,
    operation_id text NOT NULL,
    PRIMARY KEY(installation_id,file_id),
    FOREIGN KEY(installation_id,file_id,operation_id) REFERENCES openmis_control.file_annotation_event(installation_id,file_id,operation_id)
);
CREATE TABLE openmis_control.file_snapshot (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL CHECK(octet_length(id) BETWEEN 1 AND 512),
    operation_id text NOT NULL UNIQUE REFERENCES openmis_control.file_extension_intent(operation_id),
    owner_kind text NOT NULL CHECK(owner_kind IN ('objects','collections')),
    owner_id text NOT NULL CHECK(octet_length(owner_id) BETWEEN 1 AND 512),
    manifest jsonb NOT NULL CHECK(jsonb_typeof(manifest)='object' AND octet_length(manifest::text)<=8388608),
    actor_id text NOT NULL,
    created_at timestamptz NOT NULL,
    PRIMARY KEY(installation_id,id)
);
CREATE INDEX file_snapshot_owner ON openmis_control.file_snapshot(installation_id,owner_kind,owner_id,id);
CREATE TRIGGER file_extension_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.file_extension_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER file_annotation_event_guard BEFORE UPDATE OR DELETE ON openmis_control.file_annotation_event
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER file_snapshot_guard BEFORE UPDATE OR DELETE ON openmis_control.file_snapshot
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
