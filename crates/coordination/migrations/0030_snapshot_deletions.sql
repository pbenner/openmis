-- Retire only the OpenMIS group. Its immutable manifest and native per-file
-- versions remain intact; deleting a label must not purge native history.
CREATE TABLE openmis_control.file_snapshot_deletion (
    installation_id text NOT NULL,
    snapshot_id text NOT NULL,
    operation_id text NOT NULL UNIQUE REFERENCES openmis_control.file_extension_intent(operation_id),
    snapshot_revision text NOT NULL REFERENCES openmis_control.file_extension_intent(operation_id),
    actor_id text NOT NULL,
    deleted_at timestamptz NOT NULL,
    PRIMARY KEY(installation_id,snapshot_id),
    FOREIGN KEY(installation_id,snapshot_id) REFERENCES openmis_control.file_snapshot(installation_id,id)
);
CREATE TRIGGER file_snapshot_deletion_guard BEFORE UPDATE OR DELETE ON openmis_control.file_snapshot_deletion
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
