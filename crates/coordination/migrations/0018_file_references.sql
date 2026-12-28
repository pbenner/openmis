-- Derived logical references, never physical paths or permission grants.
CREATE TABLE openmis_control.file_reference (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL CHECK(id ~ '^native-file:[0-9a-f]{64}$'),
    dataset_id text NOT NULL CHECK(octet_length(dataset_id) BETWEEN 1 AND 512),
    logical_path text NOT NULL CHECK(octet_length(logical_path)<=4096),
    PRIMARY KEY(installation_id,id)
);
CREATE FUNCTION openmis_control.guard_file_reference() RETURNS trigger LANGUAGE plpgsql
AS $$ BEGIN RAISE EXCEPTION 'logical file reference identity is immutable'; END $$;
CREATE TRIGGER file_reference_guard BEFORE UPDATE OR DELETE ON openmis_control.file_reference
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_file_reference();
