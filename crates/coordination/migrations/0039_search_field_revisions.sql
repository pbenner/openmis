-- Only a native plan that proves a single property edit on one existing
-- record emits this exact set of sorted scopes. Older or broader writes,
-- including access, definition, placement and reference changes, affect '*'.
CREATE FUNCTION openmis_control.search_changed_field(scopes jsonb)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE WHEN jsonb_array_length(scopes) = 3
        AND scopes->>1 IN ('records:objects','records:collections','records:datasets')
        AND starts_with(scopes->>0, 'record:' || split_part(scopes->>1, ':', 2) || ':')
        AND starts_with(scopes->>2, 'search:property:')
        AND octet_length(scopes->>2) BETWEEN 17 AND 528
    THEN substring(scopes->>2 FROM 8) ELSE '*' END
$$;

-- A relevant publication can enter and leave the pending queue during a
-- single page read. Its monotonic revision must survive acknowledgment.
CREATE TABLE openmis_control.search_field_revision (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    field text COLLATE "C" NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    PRIMARY KEY (installation_id, field)
);
CREATE FUNCTION openmis_control.advance_search_field() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO openmis_control.search_field_revision(installation_id,field,revision)
        VALUES(NEW.installation_id,openmis_control.search_changed_field(NEW.scopes),1)
        ON CONFLICT(installation_id,field) DO UPDATE
        SET revision=openmis_control.search_field_revision.revision+1;
    RETURN NEW;
END $$;
CREATE TRIGGER search_field_published AFTER INSERT ON openmis_control.search_pending
    FOR EACH ROW EXECUTE FUNCTION openmis_control.advance_search_field();
