-- Jobless, schéma initial, PostgreSQL 16 ou plus récent.
-- Suffixe _enc : chiffré par l'application (XChaCha20-Poly1305, clé propre à l'utilisateur).
-- Suffixe _hash : empreinte à sens unique (SHA-256 pour un jeton aléatoire, HMAC-SHA-256 sinon).

CREATE TYPE contract_type AS ENUM ('cdi','cdd','interim','freelance','alternance','stage','autre');
CREATE TYPE remote_mode   AS ENUM ('sur_site','hybride','total');
CREATE TYPE offer_source  AS ENUM ('france_travail','apec','wttj','hellowork','email');
CREATE TYPE task_status   AS ENUM ('pending','running','done','failed');

-- 1. Compte et authentification
CREATE TABLE users (
  id                uuid PRIMARY KEY,
  email_enc         bytea NOT NULL,
  email_hash        bytea NOT NULL UNIQUE CHECK (octet_length(email_hash) = 32),
  password_hash     text  NOT NULL,
  email_verified_at timestamptz,
  created_at        timestamptz NOT NULL DEFAULT now(),
  last_seen_at      timestamptz
);

CREATE TABLE user_keys (
  user_id     uuid PRIMARY KEY REFERENCES users ON DELETE CASCADE,
  wrapped_dek bytea NOT NULL,
  kek_id      text  NOT NULL
);

CREATE TABLE refresh_tokens (
  id         uuid PRIMARY KEY,
  user_id    uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  family_id  uuid NOT NULL,
  token_hash bytea NOT NULL UNIQUE,
  created_at timestamptz NOT NULL DEFAULT now(),
  expires_at timestamptz NOT NULL,
  used_at    timestamptz,
  revoked_at timestamptz
);
CREATE INDEX refresh_tokens_family_idx ON refresh_tokens (family_id);
CREATE INDEX refresh_tokens_user_idx   ON refresh_tokens (user_id);

CREATE TABLE one_time_tokens (
  token_hash bytea PRIMARY KEY,
  user_id    uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  purpose    text NOT NULL CHECK (purpose IN ('verify_email','reset_password')),
  expires_at timestamptz NOT NULL,
  used_at    timestamptz
);
CREATE INDEX one_time_tokens_user_idx ON one_time_tokens (user_id);

-- Une ligne par décision, jamais modifiée. La plus récente fait foi.
CREATE TABLE consents (
  id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  user_id      uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  purpose      text NOT NULL CHECK (purpose IN ('ai_processing','offer_capture','email_alerts')),
  text_version text NOT NULL,
  granted      boolean NOT NULL,
  created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX consents_latest_idx ON consents (user_id, purpose, created_at DESC);

-- 2. Profil candidat
CREATE TABLE candidate_profiles (
  user_id      uuid PRIMARY KEY REFERENCES users ON DELETE CASCADE,
  identity_enc bytea,                       -- nom, téléphone, ville, liens, titre
  version      integer NOT NULL DEFAULT 1,  -- augmente à chaque changement
  updated_at   timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE cv_imports (
  id          uuid PRIMARY KEY,
  user_id     uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  pdf_enc     bytea,                        -- 5 Mo maximum, contrôlé par l'API
  status      task_status NOT NULL DEFAULT 'pending',
  error_code  text,
  is_current  boolean NOT NULL DEFAULT false,
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX cv_imports_user_idx ON cv_imports (user_id);
CREATE UNIQUE INDEX cv_imports_one_current ON cv_imports (user_id) WHERE is_current;

-- Un fait = une expérience, un diplôme, une compétence, un résultat chiffré.
-- Seuls les faits confirmés par l'utilisateur alimentent la génération.
CREATE TABLE profile_facts (
  id           uuid PRIMARY KEY,
  user_id      uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  parent_id    uuid,
  cv_import_id uuid REFERENCES cv_imports ON DELETE SET NULL,
  kind         text NOT NULL CHECK (kind IN
                 ('experience','achievement','education','skill','language','certification')),
  content_enc  bytea NOT NULL,
  position     integer NOT NULL DEFAULT 0,
  confirmed_at timestamptz,
  created_at   timestamptz NOT NULL DEFAULT now(),
  UNIQUE (user_id, id),
  FOREIGN KEY (user_id, parent_id) REFERENCES profile_facts (user_id, id) ON DELETE CASCADE
);
CREATE INDEX profile_facts_parent_idx ON profile_facts (user_id, parent_id);
CREATE INDEX profile_facts_import_idx ON profile_facts (cv_import_id);

CREATE TABLE search_criteria (
  user_id          uuid PRIMARY KEY REFERENCES users ON DELETE CASCADE,
  job_titles       text[] NOT NULL DEFAULT '{}',
  contract_types   contract_type[] NOT NULL DEFAULT '{cdi}',
  remote_modes     remote_mode[] NOT NULL DEFAULT '{sur_site,hybride,total}',
  excluded_sectors text[] NOT NULL DEFAULT '{}',   -- divisions NAF, deux chiffres
  private_enc      bytea,   -- salaire minimum, prétentions, employeur actuel, entreprises exclues
  version          integer NOT NULL DEFAULT 1,
  paused           boolean NOT NULL DEFAULT false,
  updated_at       timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE search_locations (
  id         uuid PRIMARY KEY,
  user_id    uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  insee_code text NOT NULL,
  label      text NOT NULL,
  lat        double precision NOT NULL CHECK (lat BETWEEN -90 AND 90),
  lon        double precision NOT NULL CHECK (lon BETWEEN -180 AND 180),
  radius_km  smallint NOT NULL CHECK (radius_km BETWEEN 0 AND 200),
  UNIQUE (user_id, insee_code)
);

-- 3. Offres
-- owner_user_id NULL : offre France Travail, partagée.
-- owner_user_id renseigné : offre lue par l'extension ou reçue par e-mail, visible de ce seul compte.
CREATE TABLE offers (
  id              uuid PRIMARY KEY,
  owner_user_id   uuid REFERENCES users ON DELETE CASCADE,
  source          offer_source NOT NULL,
  source_offer_id text NOT NULL,
  url             text NOT NULL CHECK (url LIKE 'https://%'),
  title           text NOT NULL,
  company_name    text,
  sector_code     text,
  contract_type   contract_type,
  remote_mode     remote_mode,
  salary_min_eur  integer CHECK (salary_min_eur > 0),   -- brut annuel
  salary_max_eur  integer CHECK (salary_max_eur >= salary_min_eur),
  insee_code      text,
  location_label  text,
  lat             double precision,
  lon             double precision,
  description     text NOT NULL,
  fingerprint     bytea NOT NULL,           -- titre, entreprise et lieu normalisés, pour les doublons
  published_at    timestamptz,
  first_seen_at   timestamptz NOT NULL DEFAULT now(),
  last_seen_at    timestamptz NOT NULL DEFAULT now(),
  CHECK ((source = 'france_travail') = (owner_user_id IS NULL)),
  UNIQUE NULLS NOT DISTINCT (owner_user_id, source, source_offer_id)
);
CREATE INDEX offers_recent_idx      ON offers (last_seen_at DESC);
CREATE INDEX offers_fingerprint_idx ON offers (fingerprint);

CREATE TABLE ingestion_runs (
  id           uuid PRIMARY KEY,
  source       offer_source NOT NULL,
  status       task_status NOT NULL DEFAULT 'running',
  offers_seen  integer NOT NULL DEFAULT 0,
  offers_new   integer NOT NULL DEFAULT 0,
  offers_gone  integer NOT NULL DEFAULT 0,
  error_code   text,
  started_at   timestamptz NOT NULL DEFAULT now(),
  finished_at  timestamptz
);

CREATE TABLE inbound_aliases (
  user_id     uuid PRIMARY KEY REFERENCES users ON DELETE CASCADE,
  alias_hash  bytea NOT NULL UNIQUE,
  alias_enc   bytea NOT NULL,
  created_at  timestamptz NOT NULL DEFAULT now()
);

-- Le contenu du message n'est jamais conservé, seulement le résultat du traitement.
CREATE TABLE inbound_emails (
  message_hash bytea NOT NULL,
  user_id      uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  status       task_status NOT NULL,
  offers_found integer NOT NULL DEFAULT 0,
  received_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, message_hash)
);

-- 4. Matching et sélection quotidienne
CREATE TABLE offer_matches (
  id               uuid PRIMARY KEY,
  user_id          uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  offer_id         uuid NOT NULL REFERENCES offers ON DELETE CASCADE,
  criteria_version integer NOT NULL,
  profile_version  integer NOT NULL,
  rejected_by      text CHECK (rejected_by IN
                     ('location','contract','salary','sector','company','remote','duplicate')),
  score            smallint CHECK (score BETWEEN 0 AND 100),
  reasons_enc      bytea,
  model            text,
  created_at       timestamptz NOT NULL DEFAULT now(),
  UNIQUE (user_id, offer_id, criteria_version, profile_version),
  UNIQUE (user_id, id),
  CHECK (rejected_by IS NULL OR score IS NULL)
);
CREATE INDEX offer_matches_offer_idx ON offer_matches (offer_id);

CREATE TABLE daily_selections (
  id             uuid PRIMARY KEY,
  user_id        uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  selection_date date NOT NULL,             -- jour civil à Paris
  created_at     timestamptz NOT NULL DEFAULT now(),
  UNIQUE (user_id, selection_date),
  UNIQUE (user_id, id)
);

CREATE TABLE daily_selection_items (
  selection_id uuid NOT NULL,
  user_id      uuid NOT NULL,
  match_id     uuid NOT NULL,
  rank         smallint NOT NULL CHECK (rank BETWEEN 1 AND 5),   -- 5 offres au plus
  decision     text NOT NULL DEFAULT 'pending' CHECK (decision IN ('pending','kept','rejected')),
  decided_at   timestamptz,
  PRIMARY KEY (selection_id, rank),
  UNIQUE (user_id, match_id),               -- une offre n'est jamais proposée deux fois
  FOREIGN KEY (user_id, selection_id) REFERENCES daily_selections (user_id, id) ON DELETE CASCADE,
  FOREIGN KEY (user_id, match_id)     REFERENCES offer_matches    (user_id, id) ON DELETE CASCADE
);

-- 5. Candidatures
CREATE TABLE applications (
  id                  uuid PRIMARY KEY,
  user_id             uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  offer_id            uuid REFERENCES offers ON DELETE SET NULL,
  offer_snapshot_enc  bytea NOT NULL,       -- titre, entreprise, lien : survit au retrait de l'offre
  status              text NOT NULL DEFAULT 'preparing' CHECK (status IN
                        ('preparing','to_review','approved','sent','interview','offer_received',
                         'declined','withdrawn','failed')),
  approved_version_id uuid,
  sent_at             timestamptz,
  created_at          timestamptz NOT NULL DEFAULT now(),
  updated_at          timestamptz NOT NULL DEFAULT now(),
  UNIQUE (user_id, offer_id),
  -- Rien n'est approuvé ni envoyé sans une version relue.
  CHECK (status NOT IN ('approved','sent','interview','offer_received','declined')
         OR approved_version_id IS NOT NULL),
  CHECK (status NOT IN ('sent','interview','offer_received','declined') OR sent_at IS NOT NULL)
);
CREATE INDEX applications_user_idx  ON applications (user_id, updated_at DESC);
CREATE INDEX applications_offer_idx ON applications (offer_id);

-- Une version n'est jamais modifiée : toute retouche en crée une nouvelle.
CREATE TABLE application_versions (
  id              uuid PRIMARY KEY,
  application_id  uuid NOT NULL REFERENCES applications ON DELETE CASCADE,
  version         integer NOT NULL CHECK (version > 0),
  origin          text NOT NULL CHECK (origin IN ('generated','edited')),
  letter_enc      bytea NOT NULL,
  answers_enc     bytea,                    -- questions libres et réponses
  fact_ids        uuid[] NOT NULL DEFAULT '{}',
  fact_check      text NOT NULL CHECK (fact_check IN ('passed','needs_attention','user_edited')),
  model           text,
  prompt_version  text,
  created_at      timestamptz NOT NULL DEFAULT now(),
  UNIQUE (application_id, version),
  UNIQUE (application_id, id)
);
ALTER TABLE applications
  ADD CONSTRAINT applications_approved_version_fk
  FOREIGN KEY (id, approved_version_id) REFERENCES application_versions (application_id, id)
  DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE application_events (
  id             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  application_id uuid NOT NULL REFERENCES applications ON DELETE CASCADE,
  from_status    text,
  to_status      text NOT NULL,
  actor          text NOT NULL CHECK (actor IN ('user','system')),
  occurred_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX application_events_app_idx ON application_events (application_id, occurred_at);

CREATE TABLE follow_ups (
  id             uuid PRIMARY KEY,
  application_id uuid NOT NULL REFERENCES applications ON DELETE CASCADE,
  due_on         date NOT NULL,
  note_enc       bytea,
  done_at        timestamptz
);
CREATE INDEX follow_ups_due_idx ON follow_ups (due_on) WHERE done_at IS NULL;
CREATE INDEX follow_ups_app_idx ON follow_ups (application_id);

-- 6. Exploitation
-- Tâche écrite dans la même transaction que la donnée, puis relayée vers Redis.
CREATE TABLE outbox (
  id           uuid PRIMARY KEY,
  user_id      uuid REFERENCES users ON DELETE CASCADE,
  kind         text NOT NULL CHECK (kind IN
                 ('parse_cv','score_offers','build_selection','generate_application','export_account')),
  subject_id   uuid NOT NULL,               -- identifiant seul, jamais de contenu
  dedupe_key   text NOT NULL UNIQUE,
  created_at   timestamptz NOT NULL DEFAULT now(),
  published_at timestamptz
);
CREATE INDEX outbox_pending_idx ON outbox (created_at) WHERE published_at IS NULL;
CREATE INDEX outbox_user_idx    ON outbox (user_id);

CREATE TABLE llm_usage (
  id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  user_id       uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  task          text NOT NULL,
  model         text NOT NULL,
  input_tokens  integer NOT NULL,
  output_tokens integer NOT NULL,
  created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX llm_usage_quota_idx ON llm_usage (user_id, created_at);

CREATE TABLE account_exports (
  id          uuid PRIMARY KEY,
  user_id     uuid NOT NULL REFERENCES users ON DELETE CASCADE,
  status      task_status NOT NULL DEFAULT 'pending',
  archive_enc bytea,
  expires_at  timestamptz,
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX account_exports_user_idx ON account_exports (user_id);

-- Sans clé étrangère : sert à rejouer les suppressions après restauration d'une sauvegarde.
CREATE TABLE account_deletions (
  user_id    uuid PRIMARY KEY,
  deleted_at timestamptz NOT NULL DEFAULT now()
);
