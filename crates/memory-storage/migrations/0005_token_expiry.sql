-- Migration 5: optional token expiry (agent integrations). NULL = no expiry; existing rows keep it.
ALTER TABLE principals ADD COLUMN token_expires_at_us INTEGER;
