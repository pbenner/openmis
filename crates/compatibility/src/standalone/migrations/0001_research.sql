-- New installations only. No native release or application data is imported.
REVOKE ALL ON SCHEMA openmis_research FROM PUBLIC;
CREATE TABLE openmis_research.identity (
 singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
 binding jsonb NOT NULL,
 kind text NOT NULL DEFAULT 'research' CHECK (kind='research'),
 version integer NOT NULL DEFAULT 1 CHECK(version>0),
 state text NOT NULL DEFAULT 'initializing' CHECK (state IN ('initializing','ready'))
);
CREATE TABLE openmis_research.enrollment (
 singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
 identity_id text UNIQUE NOT NULL DEFAULT gen_random_uuid()::text,
 provider text NOT NULL, subject text NOT NULL, writer_role name,
 created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE openmis_research.administrator (
 identity_id text PRIMARY KEY REFERENCES openmis_research.enrollment(identity_id)
);
CREATE TABLE openmis_research.space (
 id text PRIMARY KEY,
 code text NOT NULL UNIQUE,
 description text,
 actor text NOT NULL REFERENCES openmis_research.enrollment(identity_id),
 operation_id text NOT NULL UNIQUE,
 created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Hold a share lock on the current grant until the prepared write resolves.
-- The writer itself has no UPDATE rights on grants.
CREATE FUNCTION openmis_research.authorize_space() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
 PERFORM 1 FROM openmis_research.administrator a
 JOIN openmis_research.enrollment e USING(identity_id)
 WHERE a.identity_id=NEW.actor AND e.writer_role=session_user FOR SHARE OF a,e;
 IF NOT FOUND THEN RAISE EXCEPTION 'inactive administrator' USING ERRCODE='42501'; END IF;
 RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION openmis_research.authorize_space() FROM PUBLIC;
CREATE TRIGGER authorize_space BEFORE INSERT ON openmis_research.space
 FOR EACH ROW EXECUTE FUNCTION openmis_research.authorize_space();
