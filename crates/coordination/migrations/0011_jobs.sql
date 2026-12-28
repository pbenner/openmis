CREATE TABLE openmis_control.job (
    id text PRIMARY KEY,
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    principal text NOT NULL,
    idempotency_key text NOT NULL,
    request_digest bytea NOT NULL CHECK (octet_length(request_digest)=32),
    request_body text,
    kind text NOT NULL,
    operation_id text UNIQUE REFERENCES openmis_control.operation(id),
    state text NOT NULL CHECK (state IN ('queued','running','recovering','completed','rejected')),
    epoch bigint NOT NULL CHECK (epoch>0),
    owner text,
    attempt bigint NOT NULL DEFAULT 0 CHECK (attempt>=0),
    lease_until timestamptz,
    progress integer NOT NULL DEFAULT 0 CHECK (progress BETWEEN 0 AND 10000),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision>0),
    error_code text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (installation_id,principal,idempotency_key),
    CHECK (state<>'running' OR (owner IS NOT NULL AND lease_until IS NOT NULL)),
    CHECK (state<>'queued' OR (owner IS NULL AND lease_until IS NULL AND operation_id IS NULL)),
    CHECK (state<>'recovering' OR operation_id IS NOT NULL),
    CHECK (state<>'completed' OR operation_id IS NOT NULL),
    CHECK (state<>'rejected' OR (operation_id IS NULL AND error_code IS NOT NULL)),
    CHECK (state IN ('completed','rejected') OR request_body IS NOT NULL)
);
CREATE INDEX job_queue ON openmis_control.job(epoch,state,created_at,id) WHERE state IN ('queued','running','recovering');
CREATE FUNCTION openmis_control.guard_job() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'job request identities are permanent'; END IF;
    IF ROW(NEW.id,NEW.installation_id,NEW.principal,NEW.idempotency_key,NEW.request_digest,NEW.kind)
       IS DISTINCT FROM ROW(OLD.id,OLD.installation_id,OLD.principal,OLD.idempotency_key,OLD.request_digest,OLD.kind)
    THEN RAISE EXCEPTION 'job request identity is immutable'; END IF;
    IF OLD.operation_id IS NOT NULL AND NEW.operation_id IS DISTINCT FROM OLD.operation_id THEN RAISE EXCEPTION 'job operation link is immutable'; END IF;
    IF OLD.state IN ('completed','rejected') AND NEW.state<>OLD.state THEN RAISE EXCEPTION 'terminal jobs cannot restart'; END IF;
    IF NEW.state='completed' AND NOT EXISTS(SELECT 1 FROM openmis_control.operation WHERE id=NEW.operation_id AND state IN ('completed','failed','cancelled')) THEN RAISE EXCEPTION 'job completion requires a terminal operation'; END IF;
    IF NEW.epoch<>OLD.epoch THEN
        IF NEW.epoch<=OLD.epoch OR NOT EXISTS (
            SELECT 1 FROM openmis_control.writer_fence f JOIN openmis_control.installation i ON i.id=f.installation_id
            WHERE i.id=NEW.installation_id AND i.mode='blocked' AND i.epoch=NEW.epoch AND f.new_epoch=NEW.epoch AND f.verified_at IS NOT NULL AND NOT EXISTS(SELECT 1 FROM openmis_control.writer_fence pending WHERE pending.installation_id=i.id AND pending.old_epoch=i.epoch AND pending.verified_at IS NULL)
        ) THEN RAISE EXCEPTION 'job takeover requires verified fencing'; END IF;
    ELSIF OLD.owner IS NOT NULL AND NEW.owner IS DISTINCT FROM OLD.owner THEN
        RAISE EXCEPTION 'job owner cannot be replaced within a generation';
    END IF;
    IF NEW.attempt<>OLD.attempt AND (NEW.attempt<>OLD.attempt+1 OR OLD.owner IS NOT NULL OR NEW.owner IS NULL) THEN RAISE EXCEPTION 'invalid job attempt'; END IF;
    IF NEW.attempt=OLD.attempt AND NEW.progress<OLD.progress THEN RAISE EXCEPTION 'job progress cannot regress'; END IF;
    IF NEW.epoch=OLD.epoch AND OLD.lease_until<=clock_timestamp() AND NEW.lease_until>OLD.lease_until THEN RAISE EXCEPTION 'expired job lease cannot be renewed'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER job_guard BEFORE UPDATE OR DELETE ON openmis_control.job FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_job();
