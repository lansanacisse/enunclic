-- Étape 3 : analyse du CV, sélection quotidienne et candidatures.

-- Questions libres du formulaire, connues avant la rédaction.
ALTER TABLE applications ADD COLUMN questions_enc bytea;
-- Raison d'un échec de préparation, sans donnée personnelle.
ALTER TABLE applications ADD COLUMN error_code text;

-- Une seule relance en attente par candidature.
CREATE UNIQUE INDEX follow_ups_one_open ON follow_ups (application_id) WHERE done_at IS NULL;
