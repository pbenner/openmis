-- Retain published identities independently of the seven-day operation body.
-- Inserted with the completed receipt, never when bytes are merely prepared.
CREATE TABLE openmis_control.transfer_publication (
    transfer_id text PRIMARY KEY REFERENCES openmis_control.transfer(id),
    operation_id text NOT NULL UNIQUE REFERENCES openmis_control.operation(id),
    resources jsonb NOT NULL CHECK(jsonb_typeof(resources)='array'
        AND jsonb_array_length(resources) BETWEEN 1 AND 10000),
    published_at timestamptz NOT NULL
);
INSERT INTO openmis_control.transfer_publication(transfer_id,operation_id,resources,published_at)
    SELECT t.id,o.id,o.result_body::jsonb->'value'->'published_resources',o.completed_at
    FROM openmis_control.transfer t JOIN openmis_control.operation o ON o.id=t.operation_id
    WHERE t.state='committed' AND o.state='completed' AND o.result_body IS NOT NULL;
DO $$ BEGIN
    IF EXISTS(SELECT 1 FROM openmis_control.transfer t
              LEFT JOIN openmis_control.transfer_publication p ON p.transfer_id=t.id
              WHERE t.state='committed' AND p.transfer_id IS NULL)
    THEN RAISE EXCEPTION 'A completed transfer needs retained publication evidence before migration';
    END IF;
END $$;
CREATE TRIGGER transfer_publication_guard BEFORE UPDATE OR DELETE ON openmis_control.transfer_publication
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
