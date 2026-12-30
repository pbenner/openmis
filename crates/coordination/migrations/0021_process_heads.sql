-- A committed current pointer must name an existing immutable revision, and may
-- advance only one revision at a time. Deferred checking permits atomic creation.
ALTER TABLE openmis_control.process ADD CONSTRAINT process_head_revision
    FOREIGN KEY(installation_id,id,head)
    REFERENCES openmis_control.process_revision(installation_id,process_id,number)
    DEFERRABLE INITIALLY DEFERRED;
CREATE FUNCTION openmis_control.guard_process_head() RETURNS trigger LANGUAGE plpgsql
AS $$ BEGIN
    IF OLD.installation_id IS DISTINCT FROM NEW.installation_id OR OLD.id IS DISTINCT FROM NEW.id OR NEW.head<>OLD.head+1
    THEN RAISE EXCEPTION 'process identity and revision advancement are immutable'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER process_head_guard BEFORE UPDATE ON openmis_control.process
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_process_head();
