-- A reviewed artifact retains its source-declared version. Its immutable
-- content digest, candidate/base identity and origin distinguish extensions.
-- Supplied distribution versions remain unique as before.
DO $$ DECLARE constraint_name text; BEGIN
    FOR constraint_name IN
        SELECT c.conname FROM pg_constraint c
        WHERE c.conrelid='openmis_control.catalog_release'::regclass AND c.contype='u'
          AND (SELECT array_agg(a.attname::text ORDER BY k.ordinality)
               FROM unnest(c.conkey) WITH ORDINALITY AS k(attnum,ordinality)
               JOIN pg_attribute a ON a.attrelid=c.conrelid AND a.attnum=k.attnum)
              =ARRAY['installation_id','package_id','generation','version']
    LOOP EXECUTE format('ALTER TABLE openmis_control.catalog_release DROP CONSTRAINT %I',constraint_name); END LOOP;
END $$;
CREATE UNIQUE INDEX catalog_supplied_version
    ON openmis_control.catalog_release(installation_id,package_id,generation,version)
    WHERE NOT(metadata ? 'reviewed_origin');

-- Intent is persisted after coordinated admission and before native writes.
-- Prepared results are separate immutable rows; an absent result cannot commit.
CREATE TABLE openmis_control.model_activation_intent (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    preview_id text NOT NULL,
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=4194304),
    catalog_document text CHECK(octet_length(catalog_document)<=67108864),
    FOREIGN KEY(installation_id,preview_id) REFERENCES openmis_control.model_preview(installation_id,id)
);
CREATE TABLE openmis_control.model_activation_result (
    operation_id text PRIMARY KEY REFERENCES openmis_control.model_activation_intent(operation_id),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=4194304)
);
CREATE TABLE openmis_control.model_application (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL,
    operation_id text NOT NULL UNIQUE REFERENCES openmis_control.model_activation_result(operation_id),
    package_id text NOT NULL,
    generation text NOT NULL,
    catalog_release_id text NOT NULL,
    decided_at timestamptz NOT NULL,
    published_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=4194304),
    PRIMARY KEY(installation_id,id),
    FOREIGN KEY(installation_id,catalog_release_id) REFERENCES openmis_control.catalog_release(installation_id,id)
);
CREATE INDEX model_application_scope ON openmis_control.model_application(installation_id,package_id,generation,published_at,id);
CREATE TRIGGER model_activation_intent_guard BEFORE UPDATE OR DELETE ON openmis_control.model_activation_intent
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER model_activation_result_guard BEFORE UPDATE OR DELETE ON openmis_control.model_activation_result
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE TRIGGER model_application_guard BEFORE UPDATE OR DELETE ON openmis_control.model_application
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
