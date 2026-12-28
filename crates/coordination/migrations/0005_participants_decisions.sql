ALTER TABLE openmis_control.operation ADD COLUMN participants_declared boolean NOT NULL DEFAULT false;
ALTER TABLE openmis_control.operation ADD COLUMN intended_result_body text;

CREATE TABLE openmis_control.participant (
    operation_id text NOT NULL REFERENCES openmis_control.operation(id),
    resource text NOT NULL CHECK (length(resource) BETWEEN 1 AND 128),
    kind text NOT NULL CHECK (kind IN ('postgresql','storage')),
    transaction_id text NOT NULL UNIQUE CHECK (octet_length(transaction_id) BETWEEN 1 AND 199),
    system_identifier text,
    database_name text,
    owner_role text,
    generation_epoch bigint NOT NULL CHECK (generation_epoch>0),
    full_xid text,
    state text NOT NULL CHECK (state IN ('declared','preparing','prepared','committed','aborted','unknown')),
    prepared_at timestamptz,
    resolved_at timestamptz,
    observation text,
    PRIMARY KEY (operation_id,resource),
    CHECK (kind<>'postgresql' OR (system_identifier IS NOT NULL AND database_name IS NOT NULL AND owner_role IS NOT NULL)),
    CHECK (full_xid IS NULL OR full_xid ~ '^[0-9]{1,20}$')
);
CREATE INDEX participant_capacity ON openmis_control.participant(system_identifier,state)
    WHERE kind='postgresql' AND state NOT IN ('committed','aborted');

CREATE TABLE openmis_control.decision (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    outcome text NOT NULL CHECK (outcome IN ('commit','abort')),
    decided_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    fencing_epoch bigint NOT NULL CHECK (fencing_epoch>0),
    result_digest bytea,
    result_identity jsonb,
    error_code text,
    CHECK ((outcome='commit')=(result_digest IS NOT NULL AND result_identity IS NOT NULL)),
    CHECK (result_digest IS NULL OR octet_length(result_digest)=32),
    CHECK (outcome<>'commit' OR error_code IS NULL)
);
CREATE FUNCTION openmis_control.guard_decision() RETURNS trigger LANGUAGE plpgsql
AS $$ BEGIN RAISE EXCEPTION 'durable decisions are immutable'; END $$;
CREATE TRIGGER decision_guard BEFORE UPDATE OR DELETE ON openmis_control.decision
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_decision();

CREATE FUNCTION openmis_control.guard_participant_identity() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'participant evidence is retained'; END IF;
    IF ROW(OLD.operation_id,OLD.resource,OLD.kind,OLD.transaction_id,OLD.system_identifier,OLD.database_name,OLD.owner_role,OLD.generation_epoch)
       IS DISTINCT FROM ROW(NEW.operation_id,NEW.resource,NEW.kind,NEW.transaction_id,NEW.system_identifier,NEW.database_name,NEW.owner_role,NEW.generation_epoch)
    THEN RAISE EXCEPTION 'participant identity is immutable'; END IF;
    IF OLD.full_xid IS NOT NULL AND NEW.full_xid IS DISTINCT FROM OLD.full_xid
    THEN RAISE EXCEPTION 'native transaction identity is immutable'; END IF;
    IF OLD.state IN ('committed','aborted') AND NEW.state<>OLD.state
    THEN RAISE EXCEPTION 'resolved participant cannot restart'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER participant_identity_guard BEFORE UPDATE OR DELETE ON openmis_control.participant
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_participant_identity();
