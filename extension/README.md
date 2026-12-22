# Extension Enunclic

Une seule base TypeScript (WXT et Preact), deux versions : Firefox et Chrome.

## Essayer

Le backend doit tourner sur http://localhost:8080 (voir le README principal). Il faut Node 22 ou plus récent.

```sh
cd extension
npm ci
npm run build
```

**Chrome** : ouvrir `chrome://extensions`, activer « Mode développeur », cliquer sur « Charger l'extension
non empaquetée » et choisir le dossier `.output/chrome-mv3`. Cliquer ensuite sur l'icône Enunclic.

**Firefox 140 ou plus récent** : ouvrir `about:debugging#/runtime/this-firefox`, cliquer sur « Charger un module
complémentaire temporaire » et choisir `.output/firefox-mv3/manifest.json`. Firefox le retire à sa fermeture.

Installer à partir d'un dossier est gratuit dans les deux navigateurs.

## Commandes

| Commande | Rôle |
| --- | --- |
| `npm run dev`, `npm run dev:chrome` | Développement, avec rechargement |
| `npm run check`, `npm test` | Types et tests unitaires |
| `npm run types` | Régénère `lib/schema.d.ts` depuis `../openapi.json` |
| `npm run zip` | Archives à publier |
| `BROWSER=chrome npm run e2e` | Parcours complet dans un vrai navigateur, `firefox` par défaut |

`WXT_API_URL` change l'adresse du serveur au moment de la construction.

## Principes

- L'arrière-plan est seul à parler au réseau. Les pages ne voient jamais les jetons.
- Seule la session est conservée : jeton d'accès en mémoire, jeton de rafraîchissement sur disque.
- Aucun accès aux sites web. Il sera demandé site par site avec les adaptateurs.
- La recherche de communes interroge `geo.api.gouv.fr`, avec le seul texte saisi.

## Pas encore fait

- Lecture et remplissage des sites d'emploi (étape 5). La lettre se copie à la main.
- Téléchargement du CV depuis le panneau.
- Publication sur les boutiques, politique de confidentialité et textes d'accord relus par un juriste.
- Les données déclarées à Firefox sont à revoir avant publication.
