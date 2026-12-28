-- Cursor contents stay private, bound to principal and complete query. Checkpoints
-- are not snapshots or read grants: readers recheck access and publication.
CREATE TABLE openmis_control.read_cursor (
    token uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    principal text NOT NULL CHECK (octet_length(principal) BETWEEN 1 AND 512),
    query jsonb NOT NULL CHECK (octet_length(query::text) BETWEEN 2 AND 8192),
    checkpoint jsonb NOT NULL CHECK (octet_length(checkpoint::text) BETWEEN 2 AND 16384),
    expires_at timestamptz NOT NULL DEFAULT clock_timestamp()+interval '15 minutes'
);
CREATE INDEX read_cursor_principal ON openmis_control.read_cursor(principal);
CREATE INDEX read_cursor_expiry ON openmis_control.read_cursor(expires_at);
