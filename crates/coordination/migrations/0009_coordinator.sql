ALTER TABLE openmis_control.operation ADD COLUMN coordinated boolean NOT NULL DEFAULT false;
CREATE FUNCTION openmis_control.guard_coordinated_operation() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF NEW.coordinated IS DISTINCT FROM OLD.coordinated THEN RAISE EXCEPTION 'coordination mode is immutable'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER coordinated_operation_guard BEFORE UPDATE ON openmis_control.operation
    FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_coordinated_operation();
CREATE TABLE openmis_control.resource_write (
    resource text PRIMARY KEY CHECK (octet_length(resource) BETWEEN 1 AND 2048),
    operation_id text NOT NULL REFERENCES openmis_control.operation(id)
);
CREATE INDEX resource_write_operation ON openmis_control.resource_write(operation_id);
