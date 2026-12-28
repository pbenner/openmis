-- Existing development sessions have no authenticated subject. Revoke them rather
-- than infer a provider binding; all new sessions record the validated subject.
ALTER TABLE openmis_control.session ADD COLUMN provider_subject TEXT;
UPDATE openmis_control.session SET revoked_at=coalesce(revoked_at,clock_timestamp());
ALTER TABLE openmis_control.session ADD CONSTRAINT session_subject_length
    CHECK (provider_subject IS NULL OR length(provider_subject) BETWEEN 1 AND 4096);
