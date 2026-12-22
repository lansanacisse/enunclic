#!/bin/sh
# Crée un fichier .env avec des clés locales aléatoires. Ne remplace jamais un fichier existant.
set -eu
cd "$(dirname "$0")/.."
if [ -e .env ]; then
  echo ".env existe déjà, rien n'a été modifié" >&2
  exit 1
fi
umask 077
cat > .env <<ENV
POSTGRES_PASSWORD=$(openssl rand -hex 16)
ENUNCLIC_MASTER_KEYS=local:$(openssl rand -base64 32)
ENUNCLIC_EMAIL_HASH_KEY=$(openssl rand -base64 32)
ENUNCLIC_JWT_SECRET=$(openssl rand -hex 32)
ENUNCLIC_INBOUND_SECRET=$(openssl rand -hex 32)
ENV
echo ".env créé"
