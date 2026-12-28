ALTER TABLE openmis_control.operation ADD COLUMN publication_scopes jsonb NOT NULL DEFAULT '[]'::jsonb
    CHECK (jsonb_typeof(publication_scopes)='array');
UPDATE openmis_control.operation SET publication_scopes=targets WHERE coordinated;
CREATE FUNCTION openmis_control.guard_publication_scopes() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF NEW.publication_scopes IS DISTINCT FROM OLD.publication_scopes THEN RAISE EXCEPTION 'publication scopes are immutable'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER publication_scopes_guard BEFORE UPDATE ON openmis_control.operation
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_publication_scopes();
CREATE TABLE openmis_control.publication_version (
    resource text PRIMARY KEY CHECK (octet_length(resource) BETWEEN 1 AND 2048),
    version bigint NOT NULL CHECK (version>0)
);
CREATE TABLE openmis_control.publication_barrier (
    resource text NOT NULL REFERENCES openmis_control.publication_version(resource),
    operation_id text NOT NULL REFERENCES openmis_control.operation(id),
    PRIMARY KEY (resource,operation_id)
);
CREATE INDEX publication_barrier_operation ON openmis_control.publication_barrier(operation_id);
-- Preserve barriers for accepted work from the previous control schema. These
-- early operations have only direct target scopes; new services declare query scopes.
INSERT INTO openmis_control.publication_version(resource,version)
    SELECT DISTINCT resource,1 FROM openmis_control.resource_write;
INSERT INTO openmis_control.publication_barrier(resource,operation_id)
    SELECT resource,operation_id FROM openmis_control.resource_write;
CREATE FUNCTION openmis_control.guard_publication_version() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'publication versions are permanent'; END IF;
    IF NEW.resource<>OLD.resource OR NEW.version<>OLD.version+1 THEN RAISE EXCEPTION 'publication version must advance exactly once'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER publication_version_guard BEFORE UPDATE OR DELETE ON openmis_control.publication_version
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_publication_version();
