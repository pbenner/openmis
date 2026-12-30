-- A stop intent requests ABORT; it is never evidence that native publication
-- has already rolled back or that any staging object may be deleted.
CREATE TABLE openmis_control.transfer_stop_intent (
    transfer_id text PRIMARY KEY REFERENCES openmis_control.transfer(id),
    reason text NOT NULL CHECK(reason IN ('cancel','expire')),
    receipt_operation_id text UNIQUE REFERENCES openmis_control.operation(id) DEFERRABLE INITIALLY DEFERRED,
    publication_operation_id text REFERENCES openmis_control.operation(id),
    requested_at bigint NOT NULL,
    CHECK((reason='cancel') = (receipt_operation_id IS NOT NULL))
);
CREATE TRIGGER transfer_stop_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.transfer_stop_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();

CREATE OR REPLACE FUNCTION openmis_control.guard_transfer() RETURNS trigger LANGUAGE plpgsql AS $$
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
        OR (OLD.state='publishing' AND NEW.state IN ('committed','failed'))
        OR (OLD.state='publishing' AND NEW.state IN ('cancelled','expired') AND EXISTS(
            SELECT 1 FROM openmis_control.transfer_stop_intent s
            JOIN openmis_control.operation o ON o.id=s.publication_operation_id
            JOIN openmis_control.decision d ON d.operation_id=o.id AND d.outcome='abort'
            WHERE s.transfer_id=OLD.id AND o.id=OLD.operation_id AND o.cancel_requested
            AND NEW.state=CASE s.reason WHEN 'cancel' THEN 'cancelled' ELSE 'expired' END)))
    THEN RAISE EXCEPTION 'Invalid transfer transition'; END IF;
    RETURN NEW;
END $$;
