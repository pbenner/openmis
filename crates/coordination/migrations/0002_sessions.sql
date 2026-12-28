CREATE TABLE openmis_control.session (
    id text PRIMARY KEY CHECK (length(id) BETWEEN 1 AND 512),
    identity_id text NOT NULL CHECK (length(identity_id) BETWEEN 1 AND 512),
    provider_id text NOT NULL CHECK (length(provider_id) BETWEEN 1 AND 128),
    mode text NOT NULL CHECK (mode IN ('cookie','bearer')),
    token_digest bytea NOT NULL UNIQUE CHECK (octet_length(token_digest)=32),
    csrf_secret text NOT NULL CHECK (length(csrf_secret) BETWEEN 1 AND 4096),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    CHECK (expires_at > created_at)
);
CREATE INDEX session_identity ON openmis_control.session(identity_id);
CREATE INDEX session_expiry ON openmis_control.session(expires_at);

CREATE TABLE openmis_control.login_challenge (
    id text PRIMARY KEY CHECK (length(id) BETWEEN 1 AND 512),
    provider_id text NOT NULL CHECK (length(provider_id) BETWEEN 1 AND 128),
    mode text NOT NULL CHECK (mode IN ('cookie','bearer')),
    transient jsonb NOT NULL,
    browser_binding_digest bytea CHECK (browser_binding_digest IS NULL OR octet_length(browser_binding_digest)=32),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    CHECK (expires_at > created_at),
    CHECK ((mode='cookie') = (browser_binding_digest IS NOT NULL))
);
CREATE INDEX login_challenge_expiry ON openmis_control.login_challenge(expires_at);
