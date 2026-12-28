-- Control-only requests also exist before a writer generation has been enrolled.
-- Native operations and participants still require a strictly positive epoch.
ALTER TABLE openmis_control.operation ADD COLUMN control_only boolean NOT NULL DEFAULT false;
ALTER TABLE openmis_control.operation DROP CONSTRAINT operation_owner_epoch_check;
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_owner_epoch_check
    CHECK (owner_epoch>0 OR (owner_epoch=0 AND control_only));
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_control_kind
    CHECK (NOT control_only OR operation_id IN ('create_compatibility_assessment','create_handover','update_handover'));
ALTER TABLE openmis_control.decision DROP CONSTRAINT decision_fencing_epoch_check;
ALTER TABLE openmis_control.decision ADD CONSTRAINT decision_fencing_epoch_check CHECK (fencing_epoch>=0);
CREATE FUNCTION openmis_control.guard_management_boundary() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_TABLE_NAME='operation' THEN
        IF OLD.control_only IS DISTINCT FROM NEW.control_only THEN RAISE EXCEPTION 'operation plane is immutable'; END IF;
    ELSIF TG_TABLE_NAME='participant' THEN
        IF EXISTS(SELECT 1 FROM openmis_control.operation WHERE id=NEW.operation_id AND control_only)
        THEN RAISE EXCEPTION 'control-only operations have no native participants'; END IF;
    ELSE
        IF NEW.fencing_epoch=0 AND NOT EXISTS(SELECT 1 FROM openmis_control.operation WHERE id=NEW.operation_id AND control_only AND owner_epoch=0)
        THEN RAISE EXCEPTION 'native decisions require a writer generation'; END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER operation_plane_guard BEFORE UPDATE ON openmis_control.operation
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_management_boundary();
CREATE TRIGGER participant_plane_guard BEFORE INSERT ON openmis_control.participant
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_management_boundary();
CREATE TRIGGER decision_plane_guard BEFORE INSERT ON openmis_control.decision
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_management_boundary();

CREATE TABLE openmis_control.compatibility_report (
    id text PRIMARY KEY,
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    profile_id text NOT NULL CHECK(octet_length(profile_id) BETWEEN 1 AND 512),
    document text NOT NULL CHECK(octet_length(document)<=4194304 AND jsonb_typeof(document::jsonb)='object'),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX compatibility_report_latest ON openmis_control.compatibility_report(installation_id,created_at DESC,id DESC);
CREATE FUNCTION openmis_control.guard_compatibility_report() RETURNS trigger LANGUAGE plpgsql
AS $$ BEGIN RAISE EXCEPTION 'compatibility observations are immutable'; END $$;
CREATE TRIGGER compatibility_report_guard BEFORE UPDATE OR DELETE ON openmis_control.compatibility_report
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_compatibility_report();
ALTER TABLE openmis_control.handover ADD COLUMN advance_requested_at timestamptz;
