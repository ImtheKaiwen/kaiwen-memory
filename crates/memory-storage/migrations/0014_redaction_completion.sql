-- Migration 14 (ADR-0052 C-2, DEC-C-04): completion audit of redactions.
-- A redaction row is created together with its effects in one transaction; what follows (the
-- ledger finalization and the derived-data cleanup) is recorded here, once, so that start-up can
-- tell what is complete. Rows made before this migration keep NULL and are completed by the next
-- start. History stays immutable: existing columns, existing checksums and the 'applying' ->
-- 'applied' transition are unchanged; an audit column may be set once, from NULL.

ALTER TABLE redactions ADD COLUMN ledger_marked_at_us   INTEGER;  -- NULL: no finalizing ledger record confirmed yet
ALTER TABLE redactions ADD COLUMN derived_cleaned_at_us INTEGER;  -- NULL: derived data not confirmed cleaned
-- The report the first confirmed call returned (identifiers and counts only, never content), kept
-- so that a repeat of the same confirmation returns it unchanged. NULL for rows made before this
-- migration: the report is then rebuilt from the row and its targets.
ALTER TABLE redactions ADD COLUMN report_json TEXT;

DROP TRIGGER redactions_only_finish;
CREATE TRIGGER redactions_only_finish BEFORE UPDATE ON redactions
WHEN NOT (NEW.id = OLD.id AND NEW.workspace_id = OLD.workspace_id AND NEW.redacted_by = OLD.redacted_by
          AND NEW.at_us = OLD.at_us AND NEW.spec_json = OLD.spec_json AND NEW.report_json IS OLD.report_json
          AND (NEW.state = OLD.state OR (OLD.state = 'applying' AND NEW.state = 'applied'))
          AND (OLD.ledger_marked_at_us   IS NULL OR NEW.ledger_marked_at_us   IS OLD.ledger_marked_at_us)
          AND (OLD.derived_cleaned_at_us IS NULL OR NEW.derived_cleaned_at_us IS OLD.derived_cleaned_at_us)
          AND (NEW.state = 'applied' OR (NEW.ledger_marked_at_us IS NULL AND NEW.derived_cleaned_at_us IS NULL)))
BEGIN SELECT RAISE(ABORT, 'redaction records are immutable'); END;
