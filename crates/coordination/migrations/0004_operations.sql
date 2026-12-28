CREATE TABLE openmis_control.operation (
    id text PRIMARY KEY CHECK (length(id) BETWEEN 1 AND 512),
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    principal text NOT NULL CHECK (length(principal) BETWEEN 1 AND 512),
    idempotency_key text NOT NULL CHECK (length(idempotency_key) BETWEEN 16 AND 128),
    request_digest bytea NOT NULL CHECK (octet_length(request_digest)=32),
    request_body text,
    operation_id text NOT NULL,
    target text NOT NULL,
    allocated_ids jsonb NOT NULL CHECK (jsonb_typeof(allocated_ids)='array'),
    targets jsonb NOT NULL CHECK (jsonb_typeof(targets)='array'),
    owner_epoch bigint NOT NULL CHECK (owner_epoch>0),
    state text NOT NULL CHECK (state IN ('accepted','preparing','prepared','commit_decided','committing','completed','abort_decided','aborting','failed','cancelled','recovering')),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision>0),
    decision text CHECK (decision IN ('commit','abort')),
    result_body text,
    result_identity jsonb,
    result_pruned boolean NOT NULL DEFAULT false,
    error_code text,
    accepted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    completed_at timestamptz,
    UNIQUE (installation_id,principal,idempotency_key),
    CHECK ((state='completed')=(result_identity IS NOT NULL)),
    CHECK (state<>'completed' OR (decision='commit' AND completed_at IS NOT NULL AND ((result_body IS NOT NULL AND NOT result_pruned) OR (result_body IS NULL AND result_pruned)))),
    CHECK (state='completed' OR (result_body IS NULL AND NOT result_pruned)),
    CHECK (state NOT IN ('failed','cancelled') OR (decision='abort' AND completed_at IS NOT NULL)),
    CHECK (state<>'failed' OR error_code IS NOT NULL)
);
CREATE INDEX operation_pending ON openmis_control.operation(state,accepted_at)
    WHERE state NOT IN ('completed','failed','cancelled');
CREATE INDEX operation_prunable ON openmis_control.operation(completed_at)
    WHERE state='completed' AND NOT result_pruned;

-- Protect permanent request identities even from accidental runtime cleanup SQL.
-- Installation decommission removes the whole control database explicitly.
CREATE FUNCTION openmis_control.guard_operation_identity() RETURNS trigger
LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'operation tombstones are permanent'; END IF;
    IF ROW(OLD.id,OLD.installation_id,OLD.principal,OLD.idempotency_key,OLD.request_digest,OLD.operation_id,OLD.target,OLD.allocated_ids,OLD.targets)
       IS DISTINCT FROM ROW(NEW.id,NEW.installation_id,NEW.principal,NEW.idempotency_key,NEW.request_digest,NEW.operation_id,NEW.target,NEW.allocated_ids,NEW.targets)
    THEN RAISE EXCEPTION 'operation request identity is immutable'; END IF;
    IF OLD.decision IS NOT NULL AND NEW.decision IS DISTINCT FROM OLD.decision
    THEN RAISE EXCEPTION 'operation decision is irreversible'; END IF;
    IF OLD.state IN ('completed','failed','cancelled') AND NEW.state<>OLD.state
    THEN RAISE EXCEPTION 'terminal operation cannot restart'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER operation_identity_guard BEFORE UPDATE OR DELETE ON openmis_control.operation
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_operation_identity();
