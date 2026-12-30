-- Workflow revisions are OpenMIS control data. They do not execute research or
-- alter native metadata, and remain usable during a legacy writer epoch.
ALTER TABLE openmis_control.operation DROP CONSTRAINT operation_control_kind;
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_control_kind
    CHECK (NOT control_only OR operation_id IN ('create_compatibility_assessment','create_handover','update_handover','create_process','update_process','publish_process'));
CREATE TABLE openmis_control.process (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL,
    head bigint NOT NULL CHECK(head>0),
    workspace_kind text NOT NULL CHECK(workspace_kind IN ('spaces','projects')),
    workspace_id text NOT NULL,
    PRIMARY KEY(installation_id,id)
);
CREATE INDEX process_workspace ON openmis_control.process(installation_id,workspace_kind,workspace_id,id);
CREATE TABLE openmis_control.process_revision (
    installation_id text NOT NULL,
    process_id text NOT NULL,
    number bigint NOT NULL CHECK(number>0),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object'),
    PRIMARY KEY(installation_id,process_id,number),
    FOREIGN KEY(installation_id,process_id) REFERENCES openmis_control.process(installation_id,id),
    CHECK(document->>'id'=process_id AND document->>'revision'='process:' || process_id || ':' || number::text),
    CHECK(octet_length(document::text)<=8388608)
);
CREATE TRIGGER process_revision_guard BEFORE UPDATE OR DELETE ON openmis_control.process_revision
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
