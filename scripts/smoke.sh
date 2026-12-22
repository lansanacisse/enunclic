#!/bin/sh
# Parcours complet sur l'environnement Docker Compose local, avec des données fictives.
set -eu
API=http://127.0.0.1:8080
MAIL=http://127.0.0.1:8025
EMAIL="essai-$(date +%s)@exemple.fr"
PASSWORD="quatre chevaux verts"

fail() { echo "ÉCHEC : $1" >&2; exit 1; }
call() { # méthode, chemin, corps
  curl -fsS -X "$1" "$API/v1$2" -H "authorization: Bearer ${TOKEN:-}" \
    -H 'content-type: application/json' -d "$3"
}

for _ in $(seq 60); do curl -fs "$API/health/ready" && break; sleep 1; done
curl -fsS "$API/health/ready" || fail "l'API ne répond pas"

ACCOUNT=$(jq -nc --arg e "$EMAIL" --arg p "$PASSWORD" '{email:$e,password:$p}')
call POST /auth/register "$ACCOUNT"
CODE=
for _ in $(seq 20); do
  ID=$(curl -fsS "$MAIL/api/v1/search?query=to:$EMAIL" | jq -r '.messages[0].ID // empty')
  [ -n "$ID" ] && CODE=$(curl -fsS "$MAIL/api/v1/message/$ID" | jq -r .Text | grep -oE '[A-Z2-9]{10}' | head -n1) && break
  sleep 1
done
[ -n "$CODE" ] || fail "aucun code reçu par e-mail"
call POST /auth/verify-email "$(echo "$ACCOUNT" | jq -c --arg c "$CODE" '. + {code:$c}')"
TOKEN=$(call POST /auth/login "$ACCOUNT" | jq -r .access_token)
echo "Compte créé et confirmé"

call PUT /criteria '{"job_titles":["Contrôleur de gestion"],"contract_types":["cdi"],
  "remote_modes":["hybride","total"],"excluded_sectors":["64"],
  "locations":[{"insee_code":"69123","label":"Lyon","lat":45.758,"lon":4.835,"radius_km":100}],
  "private":{"min_salary_eur":58000,"current_employer":"Tissages Fictifs"}}' >/dev/null
echo "Critères enregistrés, attente du prochain import (deux à trois minutes au plus)"

for _ in $(seq 40); do
  EXPORT=$(call POST /account/export '{}' | jq -r .id)
  for _ in $(seq 20); do
    RESULT=$(curl -fsS "$API/v1/account/export/$EXPORT" -H "authorization: Bearer $TOKEN")
    [ "$(echo "$RESULT" | jq -r .status)" = done ] && break
    sleep 1
  done
  KEPT=$(echo "$RESULT" | jq '[.archive.matches[]? | select(.rejected_by == null)] | length')
  [ "$KEPT" -gt 0 ] && break
  sleep 5
done
echo "$RESULT" | jq -r '.archive.matches[] | "\(.rejected_by // "RETENUE")\t\(.title)"'
[ "$KEPT" -eq 2 ] || fail "2 offres attendues, $KEPT retenues"

curl -fsS -X DELETE "$API/v1/account" -H "authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' -d "$(jq -nc --arg p "$PASSWORD" '{password:$p}')"
echo "Compte supprimé, tout fonctionne"
