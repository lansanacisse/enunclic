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
non empaquetée » et choisir le dossier `.output/chrome-mv3`. Épingler ensuite l'icône Enunclic avec le
bouton en forme de puzzle.

**Firefox 140 ou plus récent** : ouvrir `about:debugging#/runtime/this-firefox`, cliquer sur « Charger un module
complémentaire temporaire » et choisir `.output/firefox-mv3/manifest.json`. Firefox le retire à sa fermeture.

Installer à partir d'un dossier est gratuit dans les deux navigateurs.

## Le parcours

1. Ouvrir une offre et cliquer sur l'icône Enunclic, ou taper Alt+Maj+E. L'agent lit l'annonce.
2. Il rédige la lettre à partir du CV déjà importé.
3. Ouvrir le formulaire et cliquer de nouveau sur l'icône. Il repère les cases et pose les questions qui restent.
4. « Remplir la page » écrit les réponses et joint le CV. L'utilisateur relit et clique lui-même sur l'envoi.

On peut lui écrire à tout moment, par exemple « raccourcis la lettre ».

`e2e/site.mjs` contient un site d'emploi inventé, avec les pièges courants des formulaires.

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
- L'extension ne voit un onglet qu'après un clic sur son icône (`activeTab`). Elle n'a accès à aucun site d'avance.
- Le code placé dans la page (`lib/page.ts`) ne clique jamais sur un bouton et n'envoie jamais un formulaire.
- Une case déjà remplie n'est pas modifiée. Une case cachée est ignorée, c'est souvent un piège à robots.
- Les questions sur la santé, l'âge, la nationalité ou la famille restent dans le panneau. Elles sont
  reconnues à leurs mots (`crates/domain/src/question.rs`), liste à compléter à l'usage.
- Le formulaire se remplit sur tous les sites sauf LinkedIn, qui interdit les extensions agissant sur ses pages.
  Sur Apec, Welcome to the Jungle, HelloWork et Indeed, l'annonce se colle à la main (`lib/sites.ts`).
- Une case à cocher n'est cochée que si l'utilisateur répond « Oui » à la question posée.
- Un formulaire venu d'un autre site, affiché dans un cadre, demande un accord du navigateur pour ce site.
- La recherche de communes interroge `geo.api.gouv.fr`, avec le seul texte saisi.

## Pas encore fait

- **Sélection quotidienne et alertes e-mail** : écrites, masquées en attendant les autorisations.
  `DAILY_SELECTION` dans `lib/features.ts` les réaffiche.
- Applications mobiles et logiciels hors du navigateur.
- Fichiers autres que le CV et la lettre, menus qui ne suivent pas les conventions du web.
- Essais sur de vrais sites d'entreprises.
- Publication sur les boutiques, politique de confidentialité et textes d'accord relus par un juriste.
- Les données déclarées à Firefox sont à revoir avant publication.
