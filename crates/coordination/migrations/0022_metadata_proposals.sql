-- Source ownership remains attached when a candidate renames its package or
-- logical namespace. Native definition codes are global in the pinned profile.
CREATE TABLE openmis_control.catalog_definition_owner (
    installation_id text NOT NULL,
    release_id text NOT NULL,
    namespace text NOT NULL,
    code text NOT NULL,
    PRIMARY KEY(installation_id,release_id,namespace,code),
    FOREIGN KEY(installation_id,release_id) REFERENCES openmis_control.catalog_release(installation_id,id)
);
CREATE INDEX catalog_owner_code ON openmis_control.catalog_definition_owner(installation_id,code);
CREATE FUNCTION openmis_control.catalog_owner_keys(document jsonb)
RETURNS TABLE(namespace text,code text) LANGUAGE sql IMMUTABLE AS $$
    SELECT DISTINCT entry->'ref'->>'namespace',entry->'ref'->>'code'
    FROM jsonb_array_elements(
        (document->'definitions'->'entityTypes') || (document->'definitions'->'propertyDefinitions') ||
        (document->'definitions'->'vocabularies') || (document->'definitions'->'behaviorReferences')
    ) AS entry
$$;
INSERT INTO openmis_control.catalog_definition_owner(installation_id,release_id,namespace,code)
    SELECT r.installation_id,r.id,k.namespace,k.code FROM openmis_control.catalog_release r
    CROSS JOIN LATERAL openmis_control.catalog_owner_keys(r.document::jsonb) k;
CREATE FUNCTION openmis_control.index_catalog_owners() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    INSERT INTO openmis_control.catalog_definition_owner(installation_id,release_id,namespace,code)
        SELECT NEW.installation_id,NEW.id,k.namespace,k.code FROM openmis_control.catalog_owner_keys(NEW.document::jsonb) k;
    RETURN NEW;
END $$;
CREATE TRIGGER catalog_owner_index AFTER INSERT ON openmis_control.catalog_release
    FOR EACH ROW EXECUTE FUNCTION openmis_control.index_catalog_owners();
CREATE TRIGGER catalog_owner_guard BEFORE UPDATE OR DELETE ON openmis_control.catalog_definition_owner
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();

ALTER TABLE openmis_control.operation DROP CONSTRAINT operation_control_kind;
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_control_kind
    CHECK (NOT control_only OR operation_id IN ('create_compatibility_assessment','create_handover','update_handover','create_process','update_process','publish_process','create_schema_proposal','update_schema_proposal'));
CREATE TABLE openmis_control.schema_proposal (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    id text NOT NULL,
    head bigint NOT NULL CHECK(head>0),
    PRIMARY KEY(installation_id,id)
);
CREATE TABLE openmis_control.schema_proposal_revision (
    installation_id text NOT NULL,
    proposal_id text NOT NULL,
    number bigint NOT NULL CHECK(number>0),
    document jsonb NOT NULL CHECK(jsonb_typeof(document)='object' AND octet_length(document::text)<=75497472),
    PRIMARY KEY(installation_id,proposal_id,number),
    FOREIGN KEY(installation_id,proposal_id) REFERENCES openmis_control.schema_proposal(installation_id,id),
    CHECK(document->>'id'=proposal_id AND document->>'revision'='proposal:' || proposal_id || ':' || number::text)
);
ALTER TABLE openmis_control.schema_proposal ADD CONSTRAINT proposal_head_revision
    FOREIGN KEY(installation_id,id,head) REFERENCES openmis_control.schema_proposal_revision(installation_id,proposal_id,number)
    DEFERRABLE INITIALLY DEFERRED;
CREATE TRIGGER proposal_revision_guard BEFORE UPDATE OR DELETE ON openmis_control.schema_proposal_revision
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_catalog_snapshot();
CREATE FUNCTION openmis_control.guard_proposal_head() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF OLD.installation_id IS DISTINCT FROM NEW.installation_id OR OLD.id IS DISTINCT FROM NEW.id OR NEW.head<>OLD.head+1
    THEN RAISE EXCEPTION 'proposal identity and revision advancement are immutable'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER proposal_head_guard BEFORE UPDATE ON openmis_control.schema_proposal
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_proposal_head();
