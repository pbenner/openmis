-- Immutable worker input for mutable-file recovery. Never a public receipt.
CREATE TABLE openmis_control.file_mutation_intent (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    resource text NOT NULL REFERENCES openmis_control.storage_binding(resource),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=8388608)
);
CREATE TRIGGER file_mutation_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.file_mutation_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
