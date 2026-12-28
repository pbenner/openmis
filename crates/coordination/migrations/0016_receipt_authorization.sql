-- Adapter-owned authorization evidence survives result/request pruning. It does
-- not confer access: services check it against fresh native permissions.
ALTER TABLE openmis_control.operation ADD COLUMN receipt_authorization jsonb;
ALTER TABLE openmis_control.operation ADD CONSTRAINT receipt_authorization_bound CHECK (
    receipt_authorization IS NULL OR (jsonb_typeof(receipt_authorization)='object' AND octet_length(receipt_authorization::text)<=131072)
);
CREATE FUNCTION openmis_control.guard_receipt_authorization() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF OLD.receipt_authorization IS DISTINCT FROM NEW.receipt_authorization THEN
        RAISE EXCEPTION 'receipt authorization evidence is immutable';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER receipt_authorization_guard BEFORE UPDATE ON openmis_control.operation FOR EACH ROW EXECUTE FUNCTION openmis_control.guard_receipt_authorization();
