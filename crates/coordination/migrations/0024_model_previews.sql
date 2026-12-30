-- Preview reports and activation scope are control data only. Creating a
-- preview never changes the native schema or claims a model was activated.
ALTER TABLE openmis_control.operation DROP CONSTRAINT operation_control_kind;
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_control_kind
    CHECK (NOT control_only OR operation_id IN (
        'create_compatibility_assessment','create_handover','update_handover',
        'create_process','update_process','publish_process','create_schema_proposal',
        'update_schema_proposal','check_schema_proposal_review','preview_model'
    ));
CREATE TABLE openmis_control.model_preview (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL,
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object'),
    PRIMARY KEY(installation_id,id),
    CHECK(document->>'id'=id AND document->>'revision'='model-preview:' || id || ':1'),
    CHECK(octet_length(document::text)<=134217728)
);
CREATE TRIGGER model_preview_guard BEFORE UPDATE OR DELETE ON openmis_control.model_preview
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
-- Empty until the activation coordinator publishes a successful application.
-- Scope is never derived from all definitions that happen to exist natively.
CREATE TABLE openmis_control.model_scope (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    package_id text NOT NULL,
    generation text NOT NULL,
    revision text NOT NULL,
    definitions jsonb NOT NULL CHECK(jsonb_typeof(definitions)='array'),
    PRIMARY KEY(installation_id,package_id,generation),
    CHECK(jsonb_array_length(definitions)<=65536),
    CHECK(octet_length(definitions::text)<=67108864)
);
