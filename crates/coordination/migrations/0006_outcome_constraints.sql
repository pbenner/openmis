-- SQL CHECK accepts NULL, so outcome invariants must explicitly reject it.
ALTER TABLE openmis_control.operation ADD CONSTRAINT operation_terminal_decision
    CHECK (state NOT IN ('completed','failed','cancelled') OR decision IS NOT NULL);
ALTER TABLE openmis_control.decision ADD CONSTRAINT decision_complete_payload_identity
    CHECK ((outcome='commit' AND result_digest IS NOT NULL AND result_identity IS NOT NULL)
        OR (outcome='abort' AND result_digest IS NULL AND result_identity IS NULL));
