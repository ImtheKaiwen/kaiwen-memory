-- Migration 2: token rotation and principal revocation (M1 remediation).
-- A disabled principal can no longer authenticate; its identity stays for history and provenance.
-- Rotation replaces token_sha256, which invalidates the old token immediately.
ALTER TABLE principals ADD COLUMN disabled_at_us INTEGER;
ALTER TABLE principals ADD COLUMN token_rotated_at_us INTEGER;
