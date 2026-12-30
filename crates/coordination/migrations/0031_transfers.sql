-- Transfer identity and accepted-chunk receipts are control-only. No native
-- dataset or process submission is created by staging.
CREATE TABLE openmis_control.transfer (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    principal text NOT NULL,
    idempotency_key text NOT NULL,
    identity jsonb NOT NULL,
    manifest jsonb NOT NULL,
    owner jsonb NOT NULL,
    resource text NOT NULL,
    staging_key text NOT NULL UNIQUE DEFAULT gen_random_uuid()::text,
    manifest_revision text NOT NULL DEFAULT gen_random_uuid()::text,
    created_at bigint NOT NULL,
    expires_at bigint NOT NULL CHECK(expires_at > created_at),
    state text NOT NULL DEFAULT 'created' CHECK(state IN ('created','uploading','staged','publishing','committed','cancelled','expired','failed')),
    received_chunks bigint NOT NULL DEFAULT 0 CHECK(received_chunks >= 0),
    version bigint NOT NULL DEFAULT 1 CHECK(version > 0),
    operation_id text UNIQUE REFERENCES openmis_control.operation(id),
    CHECK(state NOT IN ('publishing','committed') OR operation_id IS NOT NULL),
    UNIQUE(installation_id,principal,idempotency_key)
);
CREATE INDEX transfer_owner_state ON openmis_control.transfer(installation_id,principal,state);
CREATE INDEX transfer_expiry ON openmis_control.transfer(expires_at,id) WHERE state IN ('created','uploading','staged','publishing');
CREATE TABLE openmis_control.transfer_chunk (
    transfer_id text NOT NULL REFERENCES openmis_control.transfer(id),
    chunk_index bigint NOT NULL CHECK(chunk_index >= 0),
    sha256 text NOT NULL CHECK(sha256 ~ '^[0-9a-f]{64}$'),
    staging_token text NOT NULL,
    received_at bigint NOT NULL,
    PRIMARY KEY(transfer_id,chunk_index),
    UNIQUE(transfer_id,staging_token)
);
CREATE TABLE openmis_control.transfer_verification (
    transfer_id text PRIMARY KEY REFERENCES openmis_control.transfer(id),
    checksums jsonb NOT NULL,
    verified_at bigint NOT NULL
);
CREATE TRIGGER transfer_chunk_guard BEFORE UPDATE OR DELETE ON openmis_control.transfer_chunk
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER transfer_verification_guard BEFORE UPDATE OR DELETE ON openmis_control.transfer_verification
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE FUNCTION openmis_control.guard_transfer() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'Transfer audit records are immutable'; END IF;
    IF (to_jsonb(NEW)-ARRAY['state','received_chunks','version','operation_id']) IS DISTINCT FROM
       (to_jsonb(OLD)-ARRAY['state','received_chunks','version','operation_id'])
       OR NEW.version != OLD.version+1 OR NEW.received_chunks < OLD.received_chunks
       OR (OLD.operation_id IS NOT NULL AND NEW.operation_id IS DISTINCT FROM OLD.operation_id)
       OR (NEW.operation_id IS DISTINCT FROM OLD.operation_id AND NOT (OLD.state='staged' AND NEW.state='publishing'))
    THEN RAISE EXCEPTION 'Transfer identity is immutable'; END IF;
    IF NOT ((OLD.state IN ('created','uploading') AND NEW.state IN ('uploading','staged','cancelled','expired','failed'))
        OR (OLD.state='staged' AND NEW.state IN ('publishing','cancelled','expired','failed'))
        OR (OLD.state='publishing' AND NEW.state IN ('committed','failed')))
    THEN RAISE EXCEPTION 'Invalid transfer transition'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER transfer_guard BEFORE UPDATE OR DELETE ON openmis_control.transfer
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_transfer();
