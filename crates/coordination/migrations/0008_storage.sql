ALTER TABLE openmis_control.participant ADD COLUMN storage_identity jsonb;
ALTER TABLE openmis_control.participant ADD CONSTRAINT storage_identity_required
    CHECK ((kind='storage')=(storage_identity IS NOT NULL));
CREATE FUNCTION openmis_control.guard_storage_identity() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF NEW.storage_identity IS DISTINCT FROM OLD.storage_identity
    THEN RAISE EXCEPTION 'storage identity is immutable'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER storage_identity_guard BEFORE UPDATE ON openmis_control.participant
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_storage_identity();

CREATE TABLE openmis_control.storage_binding (
    resource text PRIMARY KEY,
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    identity jsonb NOT NULL
);
CREATE UNIQUE INDEX storage_native_identity ON openmis_control.storage_binding ((identity->'native'));
CREATE UNIQUE INDEX storage_state_identity ON openmis_control.storage_binding ((identity->'state'));
CREATE UNIQUE INDEX storage_staging_identity ON openmis_control.storage_binding ((identity->'staging'));
CREATE TABLE openmis_control.storage_intent (
    operation_id text NOT NULL,
    resource text NOT NULL REFERENCES openmis_control.storage_binding(resource),
    manifest jsonb NOT NULL,
    PRIMARY KEY (operation_id,resource),
    FOREIGN KEY (operation_id,resource) REFERENCES openmis_control.participant(operation_id,resource)
);
CREATE TABLE openmis_control.storage_claim (
    resource text NOT NULL,
    path text NOT NULL CHECK (octet_length(path) BETWEEN 1 AND 4096),
    operation_id text NOT NULL,
    exclusive boolean NOT NULL,
    PRIMARY KEY (resource,path,operation_id),
    FOREIGN KEY (operation_id,resource) REFERENCES openmis_control.storage_intent(operation_id,resource)
);
CREATE TABLE openmis_control.storage_stage_claim (
    resource text NOT NULL,
    artifact text NOT NULL,
    operation_id text NOT NULL,
    PRIMARY KEY (resource,artifact),
    FOREIGN KEY (operation_id,resource) REFERENCES openmis_control.storage_intent(operation_id,resource)
);
CREATE FUNCTION openmis_control.guard_storage_evidence() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    RAISE EXCEPTION 'storage evidence is immutable';
END $$;
CREATE TRIGGER storage_binding_guard BEFORE UPDATE OR DELETE ON openmis_control.storage_binding
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_storage_evidence();
CREATE TRIGGER storage_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.storage_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_storage_evidence();
CREATE TRIGGER storage_stage_claim_guard BEFORE UPDATE OR DELETE ON openmis_control.storage_stage_claim
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_storage_evidence();
