-- Stored read projections avoid parsing large declarative bundles on each
-- catalog page. Source documents and immutable activation facts are unchanged.
ALTER TABLE openmis_control.catalog_release ADD COLUMN required_capabilities jsonb
    GENERATED ALWAYS AS ((document::jsonb)->'requiredCapabilities') STORED;
ALTER TABLE openmis_control.model_application ADD COLUMN model_id text
    GENERATED ALWAYS AS (document->>'model_id') STORED;
CREATE INDEX model_application_model_history ON openmis_control.model_application
    (installation_id,model_id,decided_at,id);
