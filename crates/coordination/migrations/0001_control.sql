-- Control database only. The initializer verifies identity and ownership before this runs.
CREATE TABLE openmis_control.identity (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    format text NOT NULL CHECK (format = 'openmis.control/1'),
    database_name name NOT NULL,
    migration_role name NOT NULL,
    runtime_role name,
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);
INSERT INTO openmis_control.identity (format, database_name, migration_role)
VALUES ('openmis.control/1', current_database(), current_user);

CREATE TABLE openmis_control.installation (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    id text NOT NULL UNIQUE CHECK (char_length(id) BETWEEN 1 AND 512),
    release_manifest jsonb NOT NULL CHECK (jsonb_typeof(release_manifest) = 'object'),
    active_family text NOT NULL CHECK (active_family IN ('openbis', 'openmis', 'none')),
    epoch bigint NOT NULL CHECK (epoch >= 0),
    mode text NOT NULL CHECK (mode IN ('enabled', 'read_only', 'blocked')),
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);
