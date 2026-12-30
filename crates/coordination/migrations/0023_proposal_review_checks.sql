-- Source checks append an immutable proposal revision and permanent operation
-- receipt in the same control transaction. No native schema or data changes.
ALTER TABLE openmis_control.operation DROP CONSTRAINT operation_control_kind;
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_control_kind
    CHECK (NOT control_only OR operation_id IN (
        'create_compatibility_assessment','create_handover','update_handover',
        'create_process','update_process','publish_process',
        'create_schema_proposal','update_schema_proposal','check_schema_proposal_review'
    ));
