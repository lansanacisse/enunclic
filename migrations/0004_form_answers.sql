-- Étape 5 : remplir le formulaire d'une offre affichée.

-- Offre lue ou collée depuis une page quelconque, après un clic de l'utilisateur.
ALTER TYPE offer_source ADD VALUE 'page';

-- Réponses que l'utilisateur a demandé de retenir, par exemple son préavis.
CREATE TABLE saved_answers (
  id          uuid PRIMARY KEY,
  user_id     uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  content_enc bytea NOT NULL,               -- question et réponse
  updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX saved_answers_user ON saved_answers (user_id);

-- Consigne de l'utilisateur pour réécrire la lettre, effacée une fois appliquée.
ALTER TABLE applications ADD COLUMN instruction_enc bytea;
