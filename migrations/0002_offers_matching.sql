-- Étape 2 : import des offres, alertes e-mail et règles éliminatoires.

ALTER TABLE outbox DROP CONSTRAINT outbox_kind_check;
ALTER TABLE outbox ADD CONSTRAINT outbox_kind_check CHECK (kind IN
  ('import_offers','match_offers',
   'parse_cv','score_offers','build_selection','generate_application','export_account'));

-- Une offre importée pour un compte peut être sans rapport avec le métier d'un autre.
ALTER TABLE offer_matches DROP CONSTRAINT offer_matches_rejected_by_check;
ALTER TABLE offer_matches ADD CONSTRAINT offer_matches_rejected_by_check CHECK (rejected_by IN
  ('location','contract','salary','sector','company','remote','title','duplicate'));

-- Date de mise à jour affichée par la source, à présenter avec l'offre.
ALTER TABLE offers ADD COLUMN source_updated_at timestamptz;
CREATE INDEX offers_url_idx ON offers (url);

-- Code envoyé par Gmail pour autoriser un transfert automatique vers l'adresse de réception.
ALTER TABLE inbound_aliases ADD COLUMN forwarding_code_enc bytea;
