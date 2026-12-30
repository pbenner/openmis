-- Mutable-file identifiers never derive from a reusable logical path. Historical
-- object aliases are retained so replacements and snapshots cannot recycle IDs.
CREATE TABLE openmis_control.file_identity (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL CHECK(octet_length(id) BETWEEN 1 AND 512),
    PRIMARY KEY(installation_id,id)
);
CREATE TABLE openmis_control.file_object_alias (
    installation_id text NOT NULL,
    resource text NOT NULL REFERENCES openmis_control.storage_binding(resource),
    object_key text NOT NULL CHECK(object_key ~ '^[0-9a-f]{64}$'),
    file_id text NOT NULL,
    PRIMARY KEY(installation_id,resource,object_key),
    FOREIGN KEY(installation_id,file_id) REFERENCES openmis_control.file_identity(installation_id,id)
);
CREATE TABLE openmis_control.file_identity_head (
    installation_id text NOT NULL,
    file_id text NOT NULL,
    binding jsonb NOT NULL CHECK(jsonb_typeof(binding)='object' AND octet_length(binding::text)<=32768),
    PRIMARY KEY(installation_id,file_id),
    FOREIGN KEY(installation_id,file_id) REFERENCES openmis_control.file_identity(installation_id,id)
);
CREATE TABLE openmis_control.file_identity_intent (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='array' AND octet_length(document::text)<=8388608)
);
CREATE TRIGGER file_identity_guard BEFORE UPDATE OR DELETE ON openmis_control.file_identity
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER file_object_alias_guard BEFORE UPDATE OR DELETE ON openmis_control.file_object_alias
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER file_identity_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.file_identity_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
