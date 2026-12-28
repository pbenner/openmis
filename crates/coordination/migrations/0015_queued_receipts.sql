-- Public dispatch receipts carry only retained identity/authorization scope, never
-- their payload. These survive rejected-job request-body pruning.
ALTER TABLE openmis_control.job ADD COLUMN target text NOT NULL DEFAULT '';
ALTER TABLE openmis_control.job ADD COLUMN visibility_targets jsonb NOT NULL DEFAULT '[]';
UPDATE openmis_control.job SET target=coalesce(request_body::jsonb->>'target','');
ALTER TABLE openmis_control.job ADD CONSTRAINT job_target_bound CHECK(octet_length(target)<=512);
ALTER TABLE openmis_control.job ADD CONSTRAINT job_visibility_bound CHECK(jsonb_typeof(visibility_targets)='array' AND octet_length(visibility_targets::text)<=262144);
CREATE FUNCTION openmis_control.guard_job_scope() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF ROW(OLD.target,OLD.visibility_targets) IS DISTINCT FROM ROW(NEW.target,NEW.visibility_targets) THEN
        RAISE EXCEPTION 'job authorization scope is immutable';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER job_scope_guard BEFORE UPDATE ON openmis_control.job FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_job_scope();
CREATE INDEX job_receipt_page ON openmis_control.job(principal,created_at,id) WHERE operation_id IS NULL;
