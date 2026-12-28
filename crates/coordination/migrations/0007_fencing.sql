CREATE TABLE openmis_control.writer_fence (
    installation_id text NOT NULL REFERENCES openmis_control.installation(id),
    old_epoch bigint NOT NULL CHECK (old_epoch>0),
    inventory jsonb NOT NULL CHECK (jsonb_typeof(inventory)='object'),
    evidence jsonb,
    new_epoch bigint,
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    verified_at timestamptz,
    PRIMARY KEY (installation_id,old_epoch),
    CHECK ((new_epoch IS NULL AND evidence IS NULL AND verified_at IS NULL)
        OR (new_epoch IS NOT NULL AND new_epoch=old_epoch+1 AND evidence IS NOT NULL AND verified_at IS NOT NULL))
);
CREATE FUNCTION openmis_control.guard_writer_fence() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP='DELETE' THEN RAISE EXCEPTION 'fencing evidence is retained'; END IF;
    IF ROW(OLD.installation_id,OLD.old_epoch,OLD.inventory) IS DISTINCT FROM ROW(NEW.installation_id,NEW.old_epoch,NEW.inventory)
    THEN RAISE EXCEPTION 'fencing inventory is immutable'; END IF;
    IF OLD.verified_at IS NOT NULL THEN RAISE EXCEPTION 'verified fencing evidence is immutable'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER writer_fence_guard BEFORE UPDATE OR DELETE ON openmis_control.writer_fence
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_writer_fence();
