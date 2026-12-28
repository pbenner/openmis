-- Admission and ownership are separate: accepted jobs may finish while admission drains.
ALTER TABLE openmis_control.installation ADD COLUMN admission_open boolean NOT NULL DEFAULT true;
CREATE TABLE openmis_control.handover (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    source_family text NOT NULL CHECK (source_family IN ('openbis','openmis')),
    target_family text NOT NULL CHECK (target_family IN ('openbis','openmis')),
    old_epoch bigint NOT NULL CHECK (old_epoch>=0),
    new_epoch bigint CHECK (new_epoch>old_epoch),
    compatibility_report_id text NOT NULL CHECK (octet_length(compatibility_report_id) BETWEEN 1 AND 128),
    state text NOT NULL CHECK (state IN ('draining_legacy','legacy_fenced','openmis_verifying','openmis_active','draining_openmis','openmis_fenced','legacy_verifying','legacy_active','blocked')),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision>0),
    inventory jsonb CHECK (jsonb_typeof(inventory)='object'),
    verified_checks jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(verified_checks)='object'),
    blocking_reasons jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(blocking_reasons)='array'),
    completed_at timestamptz,
    superseded_by text REFERENCES openmis_control.handover(id) DEFERRABLE INITIALLY DEFERRED,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (installation_id,old_epoch,target_family,compatibility_report_id),
    CHECK ((completed_at IS NOT NULL)=(state IN ('openmis_active','legacy_active')))
);
CREATE UNIQUE INDEX one_pending_handover ON openmis_control.handover(installation_id) WHERE completed_at IS NULL AND superseded_by IS NULL;
CREATE FUNCTION openmis_control.guard_handover() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'handover history is permanent'; END IF;
    IF ROW(NEW.id,NEW.installation_id,NEW.source_family,NEW.target_family,NEW.old_epoch,NEW.compatibility_report_id,NEW.created_at)
       IS DISTINCT FROM ROW(OLD.id,OLD.installation_id,OLD.source_family,OLD.target_family,OLD.old_epoch,OLD.compatibility_report_id,OLD.created_at)
    THEN RAISE EXCEPTION 'handover request identity is immutable'; END IF;
    IF OLD.completed_at IS NOT NULL OR OLD.superseded_by IS NOT NULL THEN RAISE EXCEPTION 'completed handover is immutable'; END IF;
    IF OLD.inventory IS NOT NULL AND NEW.inventory IS DISTINCT FROM OLD.inventory THEN RAISE EXCEPTION 'handover inventory is immutable'; END IF;
    IF NEW.revision<>OLD.revision+1 THEN RAISE EXCEPTION 'handover revision must advance exactly once'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER handover_guard BEFORE UPDATE OR DELETE ON openmis_control.handover FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_handover();
CREATE TABLE openmis_control.handover_note (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    handover_id text NOT NULL REFERENCES openmis_control.handover(id),
    check_name text NOT NULL,
    observed_value text NOT NULL,
    evidence_ref text NOT NULL,
    observed_at timestamptz NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (octet_length(check_name) BETWEEN 1 AND 128),
    CHECK (octet_length(observed_value) BETWEEN 1 AND 2048),
    CHECK (octet_length(evidence_ref) BETWEEN 1 AND 2048)
);
CREATE TABLE openmis_control.derived_search_generation (
    installation_id text PRIMARY KEY REFERENCES openmis_control.installation(id),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision>0),
    invalidated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    handover_id text NOT NULL REFERENCES openmis_control.handover(id),
    rebuilt_epoch bigint
);
