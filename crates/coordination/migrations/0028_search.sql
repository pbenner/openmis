-- Derived data stays in the control database. Native schemas are unchanged.
CREATE TABLE openmis_control.search_publication_clock (
    installation_id text PRIMARY KEY REFERENCES openmis_control.installation(id),
    revision bigint NOT NULL CHECK (revision>0)
);
CREATE TABLE openmis_control.search_pending (
    operation_id text PRIMARY KEY REFERENCES openmis_control.operation(id),
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    scopes jsonb NOT NULL CHECK (jsonb_typeof(scopes)='array')
);
CREATE INDEX search_pending_installation ON openmis_control.search_pending(installation_id,operation_id);
CREATE FUNCTION openmis_control.enqueue_search_publication() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF NEW.state='completed' AND (TG_OP='INSERT' OR OLD.state<>'completed')
       AND EXISTS(SELECT 1 FROM jsonb_array_elements_text(NEW.publication_scopes) AS s(value)
                  WHERE value LIKE 'record:%' OR value LIKE 'records:%' OR value LIKE 'native:%') THEN
        INSERT INTO openmis_control.search_pending(operation_id,installation_id,scopes)
            VALUES(NEW.id,NEW.installation_id,NEW.publication_scopes);
        INSERT INTO openmis_control.search_publication_clock(installation_id,revision)
            VALUES(NEW.installation_id,1) ON CONFLICT(installation_id)
            DO UPDATE SET revision=openmis_control.search_publication_clock.revision+1;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER search_completed_publication AFTER INSERT OR UPDATE ON openmis_control.operation
    FOR EACH ROW EXECUTE FUNCTION openmis_control.enqueue_search_publication();

CREATE TABLE openmis_control.search_projection_state (
    installation_id text PRIMARY KEY REFERENCES openmis_control.installation(id),
    generation text NOT NULL UNIQUE,
    epoch bigint NOT NULL CHECK (epoch>0),
    legacy_revision bigint NOT NULL CHECK (legacy_revision>=0),
    encoding integer NOT NULL CHECK (encoding=1),
    worker_token text NOT NULL,
    step bigint NOT NULL DEFAULT 0 CHECK (step>=0),
    lease_until timestamptz NOT NULL,
    checkpoint jsonb,
    scan_complete boolean NOT NULL DEFAULT false,
    schema_document jsonb NOT NULL DEFAULT '{}'
);
CREATE TABLE openmis_control.search_record (
    -- Retired generations are removed in bounded batches after the atomic switch.
    generation text NOT NULL,
    kind text COLLATE "C" NOT NULL CHECK (kind IN ('spaces','projects','collections','objects','datasets')),
    id text COLLATE "C" NOT NULL CHECK (octet_length(id) BETWEEN 1 AND 1024),
    source_revision text NOT NULL CHECK (octet_length(source_revision) BETWEEN 1 AND 2048),
    PRIMARY KEY(generation,kind,id)
);
CREATE TABLE openmis_control.search_field (
    generation text NOT NULL,
    kind text COLLATE "C" NOT NULL,
    id text COLLATE "C" NOT NULL,
    field text COLLATE "C" NOT NULL CHECK (octet_length(field) BETWEEN 1 AND 521),
    value_document text NOT NULL,
    is_null boolean NOT NULL,
    equality_key bytea NOT NULL,
    order_key bytea,
    text_value bytea,
    PRIMARY KEY(generation,kind,id,field),
    FOREIGN KEY(generation,kind,id) REFERENCES openmis_control.search_record(generation,kind,id) ON DELETE CASCADE
);
-- Prefix indexes stay bounded even for long metadata values. Every candidate
-- comparison also uses the full key; truncation never defines equality/order.
CREATE INDEX search_field_equal ON openmis_control.search_field(generation,field,substring(equality_key FROM 1 FOR 128));
CREATE INDEX search_field_order ON openmis_control.search_field(generation,field,substring(order_key FROM 1 FOR 128));
