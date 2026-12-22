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
call POST /auth/verify-email "$(printf '%s' "$ACCOUNT" | jq -c --arg c "$CODE" '. + {code:$c}')"
TOKEN=$(call POST /auth/login "$ACCOUNT" | jq -r .access_token)
echo "Compte créé et confirmé"

get() { curl -fsS "$API/v1$1" -H "authorization: Bearer $TOKEN"; }
wait_for() { # chemin, filtre jq, valeur attendue, secondes au plus
  for _ in $(seq "$4"); do
    RESULT=$(get "$1")
    [ "$(printf '%s' "$RESULT" | jq -r "$2")" = "$3" ] && return
    sleep 1
  done
  printf '%s' "$RESULT" | jq . >&2
  fail "$1 n'a pas atteint « $3 »"
}

VERSION=$(get /consents | jq -r '.[0].current_text_version')
call PUT /consents "$(jq -nc --arg v "$VERSION" '{purpose:"ai_processing",granted:true,text_version:$v}')" >/dev/null
call PATCH /profile '{"first_name":"Camille","last_name":"Exemple"}' >/dev/null
call PUT /criteria '{"job_titles":["Contrôleur de gestion"],"contract_types":["cdi"],
  "remote_modes":["hybride","total"],"excluded_sectors":["64"],
  "locations":[{"insee_code":"69123","label":"Lyon","lat":45.758,"lon":4.835,"radius_km":100}],
  "private":{"min_salary_eur":58000,"current_employer":"Tissages Fictifs"}}' >/dev/null

CV=$(curl -fsS "$API/v1/profile/cv" -H "authorization: Bearer $TOKEN" -H 'content-type: application/pdf' \
  --data-binary "@$(dirname "$0")/../crates/infra/tests/fixtures/cv-fictif.pdf" | jq -r .id)
wait_for "/profile/cv/$CV" .status done 60
for FACT in $(printf '%s' "$RESULT" | jq -r '.to_confirm[].id'); do
  call PATCH "/profile/facts/$FACT" '{"confirm":true}' >/dev/null
done
echo "CV lu, $(printf '%s' "$RESULT" | jq '.to_confirm | length') faits confirmés"

echo "Attente des offres et de la sélection du jour (quatre minutes au plus)"
wait_for /selections/today .status ready 240
printf '%s' "$RESULT" | jq -r '.items[] | "\(.rank). \(.score)/100  \(.offer.title), \(.offer.company // "entreprise non précisée")"'
[ "$(printf '%s' "$RESULT" | jq '.items | length')" -eq 2 ] || fail "2 offres attendues"

OFFER=$(printf '%s' "$RESULT" | jq -r '.items[0].offer.id')
APPLICATION=$(call POST /applications "$(jq -nc --arg o "$OFFER" '{offer_id:$o,questions:[{label:"Votre préavis ?"}]}')" | jq -r .id)
wait_for "/applications/$APPLICATION" .status to_review 60
printf '%s' "$RESULT" | jq -e '.versions[0].findings == []' >/dev/null || fail "la lettre contient des inventions"
[ "$(curl -s -o /dev/null -w '%{http_code}' "$API/v1/applications/$APPLICATION/fill" -H "authorization: Bearer $TOKEN")" = 409 ] \
  || fail "le remplissage doit attendre l'approbation"
LETTER=$(printf '%s' "$RESULT" | jq -r '.versions[0].id')
call POST "/applications/$APPLICATION/approve" "$(jq -nc --arg v "$LETTER" '{version_id:$v}')" >/dev/null
get "/applications/$APPLICATION/fill" | jq -r .letter
call POST "/applications/$APPLICATION/sent" '{}' | jq -e '.status == "sent"' >/dev/null
echo "Candidature relue, approuvée et suivie"

curl -fsS -X DELETE "$API/v1/account" -H "authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' -d "$(jq -nc --arg p "$PASSWORD" '{password:$p}')"
echo "Compte supprimé, tout fonctionne"
