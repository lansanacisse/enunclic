-- Connexion facultative au compte ChatGPT de l'utilisateur.

ALTER TABLE consents DROP CONSTRAINT consents_purpose_check;
ALTER TABLE consents ADD CONSTRAINT consents_purpose_check
  CHECK (purpose IN ('ai_processing','openai_processing','offer_capture','email_alerts'));

-- Identifie cette installation auprès d'OpenAI. Une seule ligne.
CREATE TABLE installation (
  id     uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  unique_row boolean NOT NULL DEFAULT true UNIQUE CHECK (unique_row)
);
INSERT INTO installation DEFAULT VALUES;

-- Session ouverte chez OpenAI. Le mot de passe n'est jamais connu d'Enunclic.
CREATE TABLE chatgpt_accounts (
  user_id     uuid PRIMARY KEY REFERENCES users ON DELETE CASCADE,
  content_enc bytea NOT NULL,               -- identifiant client, adresse, jetons, modèle
  updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Connexions commencées, valables dix minutes et une seule fois.
CREATE TABLE chatgpt_attempts (
  state_hash  bytea PRIMARY KEY,
  user_id     uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  content_enc bytea NOT NULL,               -- valeurs secrètes de cette tentative
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX chatgpt_attempts_user ON chatgpt_attempts (user_id);
