-- Private worker verification input; this is never a successful public result.
-- It survives a worker restart so recovery need not rerun native registration.
CREATE TABLE openmis_control.transfer_result_intent (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    transfer_id text NOT NULL UNIQUE REFERENCES openmis_control.transfer(id),
    document jsonb NOT NULL,
    CHECK(jsonb_typeof(document)='object')
);
CREATE TRIGGER transfer_result_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.transfer_result_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
