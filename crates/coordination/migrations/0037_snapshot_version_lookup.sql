-- Known version lookup must not load or scan every full snapshot manifest.
CREATE INDEX file_snapshot_version_lookup ON openmis_control.file_snapshot
    USING gin (manifest jsonb_path_ops);
