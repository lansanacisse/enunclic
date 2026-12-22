# Enunclic

Assistant de candidature pour les cadres en France : une extension Chrome et Firefox, un backend Rust.
L'extension remplit, l'humain envoie.

Ce dépôt contient les étapes 1 à 4 :

1. comptes, sessions, profil, critères, consentements, export et suppression ;
2. import des offres, alertes e-mail et règles éliminatoires ;
3. lecture du CV, score, sélection du jour, lettres et suivi des candidatures ;
4. extension Chrome et Firefox avec panneau latéral, voir [extension/README.md](extension/README.md).

## Lancer en local

Il faut Docker avec Compose. Sous Windows, installez Docker Desktop et lancez ces commandes dans Git Bash.

```sh
./scripts/init-env.sh        # crée .env avec des clés aléatoires
docker compose up --build
```

L'API répond sur http://localhost:8080 et les e-mails de test s'affichent sur http://localhost:8025.

Pour voir le parcours complet, de l'inscription à la candidature (`curl` et `jq` nécessaires) :

```sh
./scripts/smoke.sh
```

Les offres viennent d'un service fictif, qui imite l'API France Travail. Pour utiliser la vraie,
définissez `ENUNCLIC_FT_CLIENT_ID`, `ENUNCLIC_FT_CLIENT_SECRET`, `ENUNCLIC_FT_TOKEN_URL` et
`ENUNCLIC_FT_API_URL` dans `.env`, et espacez les imports avec `ENUNCLIC_IMPORT_EVERY_MINUTES=360`.

Les textes viennent aussi d'un modèle fictif. Pour utiliser Mistral, définissez
`ENUNCLIC_MISTRAL_API_KEY` et `ENUNCLIC_MISTRAL_API_URL=https://api.eu.mistral.ai` dans `.env`.

À la main :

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
export DATABASE_URL=postgres://enunclic:MOT_DE_PASSE@localhost:5432/enunclic   # voir .env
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

Après avoir modifié une route : `cargo run -p enunclic-api -- openapi > openapi.json`.

## Organisation

| Dossier | Rôle |
| --- | --- |
| `crates/domain` | Règles métier, sans entrée-sortie |
| `crates/infra` | SQL, chiffrement, e-mails, configuration |
| `crates/api` | API HTTP (`serve`, `migrate`, `openapi`) |
| `crates/worker` | Tâches lentes et durées de conservation |
| `crates/fake-france-travail` | Offres fictives, pour le développement et les tests |
| `crates/fake-mistral` | Modèle fictif, avec des erreurs volontaires |
| `extension` | Extension Chrome et Firefox |
| `migrations` | Schéma PostgreSQL |

## Configuration

Chaque variable accepte une variante `_FILE`, qui lit la valeur dans un fichier. C'est la forme à
utiliser en production avec un gestionnaire de secrets.

| Variable | Utilisée par | Rôle |
| --- | --- | --- |
| `ENUNCLIC_DATABASE_URL` | tous | PostgreSQL |
| `ENUNCLIC_MASTER_KEYS` | API, worker | `id:base64,id:base64`, la première clé chiffre les nouveaux comptes |
| `ENUNCLIC_EMAIL_HASH_KEY` | API, worker | Recherche des e-mails. Ne peut pas changer une fois des comptes créés |
| `ENUNCLIC_JWT_SECRET` | API | 32 caractères au moins |
| `ENUNCLIC_SMTP_URL`, `ENUNCLIC_MAIL_FROM` | API | Envoi des e-mails |
| `ENUNCLIC_REDIS_URL` | worker | File de tâches |
| `ENUNCLIC_FT_CLIENT_ID`, `ENUNCLIC_FT_CLIENT_SECRET` | worker | Identifiants France Travail. Sans eux, pas d'import |
| `ENUNCLIC_FT_TOKEN_URL`, `ENUNCLIC_FT_API_URL` | worker | Adresses de la vraie API par défaut |
| `ENUNCLIC_IMPORT_EVERY_MINUTES` | worker | 360 par défaut |
| `ENUNCLIC_MISTRAL_API_KEY` | worker | Sans elle, ni CV, ni sélection, ni lettre |
| `ENUNCLIC_MISTRAL_API_URL` | worker | `https://api.eu.mistral.ai` par défaut, pour un traitement en Europe |
| `ENUNCLIC_MISTRAL_FAST_MODEL` | worker | Lecture de CV et score, `mistral-small-latest` par défaut |
| `ENUNCLIC_MISTRAL_WRITING_MODEL` | worker | Lettres, `mistral-medium-latest` par défaut |
| `ENUNCLIC_CHATGPT_ENABLED` | API, worker | `false` par défaut, `true` dans `compose.yaml`. Réservé à une installation locale, sauf accord d'OpenAI |
| `ENUNCLIC_CHATGPT_MODEL` | API | Modèle ChatGPT proposé au départ, sinon le premier de la liste du compte |
| `ENUNCLIC_SELECTION_FROM_HOUR` | worker | 5 par défaut, heure de Paris |
| `ENUNCLIC_SELECTION_EVERY_MINUTES` | worker | 30 par défaut |
| `ENUNCLIC_CAPTURE_SITES` | API | Sites dont les pages peuvent être lues avec leur accord : `apec`, `wttj`, `hellowork`. Aucun par défaut, l'utilisateur colle alors l'annonce |
| `ENUNCLIC_INBOUND_DOMAIN` | API | Domaine des adresses de réception des alertes |
| `ENUNCLIC_INBOUND_SECRET` | API | Secret du service d'e-mail entrant, 32 caractères au moins. Sans lui, réception fermée |
| `ENUNCLIC_HTTP_ADDR` | API | `127.0.0.1:8080` par défaut |
| `ENUNCLIC_TRUST_PROXY` | API | `true` seulement derrière un proxy qui complète `X-Forwarded-For` |
| `ENUNCLIC_AUTH_REQUESTS_PER_MINUTE` | API | 10 par défaut, par adresse IP |
| `ENUNCLIC_REQUESTS_PER_MINUTE` | API | 120 par défaut, par adresse IP et par compte |

## Règles éliminatoires

Une offre est écartée si son contrat, son lieu, son salaire maximum, son secteur, son entreprise, son
mode de télétravail ou son intitulé ne convient pas, ou si elle double une offre déjà retenue. Une
information absente n'écarte jamais une offre : elle est notée « à vérifier ». Le code est dans
`crates/domain/src/matching.rs`.

## Utiliser son compte ChatGPT

Un abonné ChatGPT Plus ou Pro peut connecter son compte dans les réglages. Il s'identifie sur le site
d'OpenAI, qui remet à Enunclic une autorisation. Le mot de passe n'est jamais demandé ni reçu ici.
Les jetons sont chiffrés avec la clé du compte et révoqués à la déconnexion.

OpenAI ouvre cet usage aux projets open source et aux installations locales. Une version hébergée ou
payante doit remplir son [formulaire](https://developers.openai.com/siwc/request-client-id) avant de
l'activer. Si la session prend fin ou si le forfait est épuisé, Enunclic le dit et ne repasse pas à
Mistral sans que l'utilisateur le demande.

## Ce que voit le modèle de langage

Rien ne part sans l'accord `ai_processing`, ni chez OpenAI sans l'accord `openai_processing`. Le prénom, le nom, l'employeur actuel, les e-mails, les
liens et les numéros de téléphone sont remplacés par des repères, puis rétablis dans la réponse. Cela
suppose que le candidat a rempli son identité et son employeur avant d'importer son CV. Une adresse
postale, un ancien employeur ou une école restent visibles du modèle.

Un compte est limité à 30 offres évaluées et 20 candidatures par jour, et à 400 000 jetons.

## Contrôle des faits

Seuls les faits confirmés par le candidat servent à rédiger. Un contrôle sans IA cherche ensuite dans
la lettre les nombres, durées, noms, outils, langues et diplômes absents du profil. En cas d'écart, la
lettre est redemandée une fois. S'il en reste, les passages sont signalés et l'approbation exige une
confirmation. Ce contrôle ne voit pas tout, par exemple une mission plausible sans chiffre ni nom, d'où
la relecture obligatoire. Le code est dans `crates/domain/src/fact_check.rs`.

## Recevoir les alertes e-mail

Le service d'e-mail entrant doit envoyer chaque message brut à `POST /hooks/inbound-email`, avec les
en-têtes `Authorization: Bearer <ENUNCLIC_INBOUND_SECRET>` et `X-Enunclic-Recipient: <destinataire>`.
Le message n'est pas conservé. Seuls les liens directs vers une offre sont lus. Les liens de suivi
sont ignorés, car les résoudre obligerait à visiter le site.

## Ce qui n'est pas encore fait

Prévu dans les étapes suivantes :

- adaptateurs de sites (étape 5) ;
- rappel des relances : la date est enregistrée, aucun message n'est envoyé.

À vérifier avec de vraies données, car tout n'a tourné que sur des exemples fictifs :

- L'accès à l'API France Travail, et la façon dont elle traite les codes de Paris, Lyon et Marseille.
- La licence des offres : affichage complet, source et date de mise à jour.
- La qualité des lettres et des scores avec Mistral. Aucun appel réel n'a encore été fait.
- La présence des modèles choisis sur le point d'accès européen de Mistral.
- La lecture de vrais CV, surtout en colonnes. Un CV scanné est refusé avec une explication.
- Les vraies alertes de chaque site. Si leurs liens passent par une adresse de suivi, aucune offre
  n'en sera tirée.
- Le code envoyé par Gmail lors d'un transfert automatique.
- La forme des adresses d'offres des trois sites, et les conditions d'utilisation de l'Apec.

À régler avant toute mise en production :

- Les textes de consentement ne sont pas rédigés, seule leur version existe.
- La table `account_deletions` disparaît avec la base. Elle doit être copiée ailleurs pour pouvoir
  rejouer les suppressions après la restauration d'une sauvegarde.
- Aucune commande ne rechiffre les clés des comptes quand la clé maître change. L'ancienne clé doit
  rester configurée.
- Les limites de débit sont en mémoire et ne valent que pour une seule instance de l'API.
- L'export doit être complété à chaque étape qui ajoute des données personnelles.
- HTTPS, sauvegardes, supervision et déploiement ne sont pas fournis.
- Aucun service d'e-mail entrant n'est choisi.
