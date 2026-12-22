# Jobless

Assistant de candidature pour les cadres en France : une extension Chrome et Firefox, un backend Rust.
L'extension remplit, l'humain envoie.

Ce dépôt contient l'étape 1 : comptes, sessions, profil, critères, consentements, export et suppression.

## Lancer en local

Il faut Docker avec Compose.

```sh
./scripts/init-env.sh        # crée .env avec des clés aléatoires
docker compose up --build
```

L'API répond sur http://localhost:8080 et les e-mails de test s'affichent sur http://localhost:8025.

```sh
curl -i localhost:8080/v1/auth/register -H 'content-type: application/json' \
  -d '{"email":"camille@exemple.fr","password":"quatre chevaux verts"}'
# Copier le code reçu dans Mailpit
curl -i localhost:8080/v1/auth/verify-email -H 'content-type: application/json' \
  -d '{"email":"camille@exemple.fr","password":"quatre chevaux verts","code":"CODE"}'
curl localhost:8080/v1/auth/login -H 'content-type: application/json' \
  -d '{"email":"camille@exemple.fr","password":"quatre chevaux verts"}'
```

`docker compose down -v` efface aussi les données. Si vous supprimez `.env`, les données déjà
chiffrées deviennent illisibles.

## Développer

Il faut Rust 1.94 ou plus récent et une base PostgreSQL 16. Chaque test crée puis supprime sa propre base.

```sh
export DATABASE_URL=postgres://jobless:MOT_DE_PASSE@localhost:5432/jobless   # voir .env
export SQLX_OFFLINE=true
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Après avoir modifié une requête SQL, la base doit être à jour et les métadonnées régénérées :

```sh
cargo install sqlx-cli --version 0.9.1 --no-default-features --features rustls,postgres
unset SQLX_OFFLINE
sqlx migrate run
cargo sqlx prepare --workspace -- --all-targets
```

Après avoir modifié une route : `cargo run -p jobless-api -- openapi > openapi.json`.

## Organisation

| Dossier | Rôle |
| --- | --- |
| `crates/domain` | Règles métier, sans entrée-sortie |
| `crates/infra` | SQL, chiffrement, e-mails, configuration |
| `crates/api` | API HTTP (`serve`, `migrate`, `openapi`) |
| `crates/worker` | Tâches lentes et durées de conservation |
| `migrations` | Schéma PostgreSQL |

## Configuration

Chaque variable accepte une variante `_FILE`, qui lit la valeur dans un fichier. C'est la forme à
utiliser en production avec un gestionnaire de secrets.

| Variable | Utilisée par | Rôle |
| --- | --- | --- |
| `JOBLESS_DATABASE_URL` | tous | PostgreSQL |
| `JOBLESS_MASTER_KEYS` | API, worker | `id:base64,id:base64`, la première clé chiffre les nouveaux comptes |
| `JOBLESS_EMAIL_HASH_KEY` | API, worker | Recherche des e-mails. Ne peut pas changer une fois des comptes créés |
| `JOBLESS_JWT_SECRET` | API | 32 caractères au moins |
| `JOBLESS_SMTP_URL`, `JOBLESS_MAIL_FROM` | API | Envoi des e-mails |
| `JOBLESS_REDIS_URL` | worker | File de tâches |
| `JOBLESS_HTTP_ADDR` | API | `127.0.0.1:8080` par défaut |
| `JOBLESS_TRUST_PROXY` | API | `true` seulement derrière un proxy qui complète `X-Forwarded-For` |
| `JOBLESS_AUTH_REQUESTS_PER_MINUTE` | API | 10 par défaut, par adresse IP |
| `JOBLESS_REQUESTS_PER_MINUTE` | API | 120 par défaut, par adresse IP et par compte |

## Ce qui n'est pas encore fait

Prévu dans les étapes suivantes :

- import de CV et confirmation des faits extraits (étape 3) ;
- offres France Travail, alertes e-mail et règles de matching (étape 2) ;
- score fin, sélection quotidienne et lettres (étape 3) ;
- extension et panneau latéral (étape 4), adaptateurs de sites (étape 5) ;
- candidatures, versions et relances : les tables existent, pas les routes.

À régler avant toute mise en production :

- Les textes de consentement ne sont pas rédigés, seule leur version existe.
- La table `account_deletions` disparaît avec la base. Elle doit être copiée ailleurs pour pouvoir
  rejouer les suppressions après la restauration d'une sauvegarde.
- Aucune commande ne rechiffre les clés des comptes quand la clé maître change. L'ancienne clé doit
  rester configurée.
- Les limites de débit sont en mémoire et ne valent que pour une seule instance de l'API.
- L'export doit être complété à chaque étape qui ajoute des données personnelles.
- HTTPS, sauvegardes, supervision et déploiement ne sont pas fournis.
- La suppression automatique ne couvre que les sessions, les codes, les exports et les comptes jamais
  confirmés. Les autres durées arriveront avec leurs données.
