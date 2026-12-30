-- Supplied catalog artifacts are control data, never native schema mutations.
-- Approval derives from trusted distribution configuration. Installation does
-- not activate definitions or attest native compatibility.
CREATE TABLE openmis_control.catalog_authority (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL,
    revision text NOT NULL,
    policy jsonb NOT NULL CHECK(jsonb_typeof(policy)='object'),
    PRIMARY KEY(installation_id,id,revision)
);
CREATE TABLE openmis_control.catalog_manifest (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    revision text NOT NULL,
    snapshot jsonb NOT NULL CHECK(jsonb_typeof(snapshot)='object'),
    PRIMARY KEY(installation_id,revision)
);
CREATE TABLE openmis_control.catalog_release (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL CHECK(id ~ '^schema:[0-9a-f]{64}$'),
    package_id text NOT NULL,
    generation text NOT NULL,
    version text NOT NULL,
    manifest_revision text NOT NULL,
    metadata jsonb NOT NULL CHECK(jsonb_typeof(metadata)='object'),
    document text NOT NULL CHECK(octet_length(document)<=67108864),
    PRIMARY KEY(installation_id,id),
    UNIQUE(installation_id,package_id,generation,version),
    FOREIGN KEY(installation_id,manifest_revision)
        REFERENCES openmis_control.catalog_manifest(installation_id,revision),
    CHECK(id='schema:' || encode(sha256(convert_to(document,'UTF8')),'hex')),
    CHECK(metadata->>'id'=id AND metadata->>'policy_revision'=manifest_revision)
);
CREATE FUNCTION openmis_control.guard_catalog_snapshot() RETURNS trigger LANGUAGE plpgsql
AS $$ BEGIN RAISE EXCEPTION 'catalog source and authority snapshots are immutable'; END $$;
CREATE TRIGGER catalog_authority_guard BEFORE UPDATE OR DELETE ON openmis_control.catalog_authority
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER catalog_manifest_guard BEFORE UPDATE OR DELETE ON openmis_control.catalog_manifest
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER catalog_release_guard BEFORE UPDATE OR DELETE ON openmis_control.catalog_release
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
