ALTER TABLE openmis_control.operation ADD COLUMN cancel_requested boolean NOT NULL DEFAULT false;
ALTER TABLE openmis_control.operation ADD CONSTRAINT cancelled_cannot_commit
    CHECK (NOT cancel_requested OR decision IS DISTINCT FROM 'commit');
CREATE FUNCTION openmis_control.guard_cancellation() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF OLD.cancel_requested AND NOT NEW.cancel_requested THEN
        RAISE EXCEPTION 'a cancellation request is permanent';
    END IF;
    IF NOT OLD.cancel_requested AND NEW.cancel_requested AND
       (OLD.decision IS NOT NULL OR OLD.state IN ('completed','failed','cancelled')) THEN
        RAISE EXCEPTION 'a decided operation cannot be cancelled';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER operation_cancellation_guard BEFORE UPDATE ON openmis_control.operation
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_cancellation();
CREATE INDEX operation_principal_page ON openmis_control.operation(principal,accepted_at,id);
CREATE INDEX operation_page ON openmis_control.operation(accepted_at,id);
-- Opaque, expiring cursors bind the caller, query and ordering without disclosing
-- hidden operation IDs. The service bounds both their count and scan work.
CREATE TABLE openmis_control.operation_cursor (
    token uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    principal text NOT NULL,
    administrator boolean NOT NULL,
    state text,
    page_limit integer NOT NULL CHECK (page_limit BETWEEN 1 AND 200),
    after_id text NOT NULL REFERENCES openmis_control.operation(id),
    expires_at timestamptz NOT NULL DEFAULT clock_timestamp()+interval '15 minutes'
);
CREATE INDEX operation_cursor_owner ON openmis_control.operation_cursor(principal);
CREATE INDEX operation_cursor_expiry ON openmis_control.operation_cursor(expires_at);
