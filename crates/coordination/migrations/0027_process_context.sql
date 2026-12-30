-- Guided records retain workflow provenance exclusively in the control database.
-- Staging is not successful provenance: only verified atomic publication inserts
-- a submission, in the same transaction that completes its operation receipt.
CREATE TABLE openmis_control.process_submission_intent (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=65536)
);
CREATE TABLE openmis_control.process_submission (
    operation_id text PRIMARY KEY REFERENCES openmis_control.process_submission_intent(operation_id),
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    process_id text NOT NULL,
    process_revision text NOT NULL,
    node_id text NOT NULL,
    binding_role text NOT NULL CHECK(binding_role IN ('input','output')),
    binding jsonb NOT NULL CHECK(jsonb_typeof(binding)='object'),
    entity_kind text NOT NULL CHECK(entity_kind IN ('collections','objects','datasets')),
    entity_id text NOT NULL,
    entity_revision text NOT NULL,
    actor_id text NOT NULL,
    submitted_at timestamptz NOT NULL,
    FOREIGN KEY(installation_id,process_id) REFERENCES openmis_control.process(installation_id,id),
    UNIQUE(operation_id,entity_kind,entity_id)
);
CREATE INDEX process_submission_entity ON openmis_control.process_submission(installation_id,entity_kind,entity_id,submitted_at,operation_id);
CREATE TRIGGER process_submission_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.process_submission_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER process_submission_guard BEFORE UPDATE OR DELETE ON openmis_control.process_submission
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();

CREATE TABLE openmis_control.operation_validation_error (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    fields jsonb NOT NULL CHECK(jsonb_typeof(fields)='array' AND octet_length(fields::text)<=262144)
);
CREATE TRIGGER operation_validation_error_guard BEFORE UPDATE OR DELETE ON openmis_control.operation_validation_error
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
