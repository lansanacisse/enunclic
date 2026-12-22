import { defineConfig } from 'wxt';

const api = new URL(process.env.WXT_API_URL ?? 'http://localhost:8080');
const GEO = 'https://geo.api.gouv.fr';

export default defineConfig({
  browser: 'firefox',
  manifestVersion: 3,
  manifest: ({ browser }) => ({
    name: 'Enunclic',
    description: 'Prépare votre candidature à partir de votre CV et remplit le formulaire. Vous relisez et vous envoyez.',
    // Le clic sur l'icône donne accès à l'onglet affiché, et à lui seul.
    action: { default_title: 'Ouvrir Enunclic sur cette page', ...(browser === 'firefox' && { default_area: 'navbar' }) },
    commands: { _execute_action: { suggested_key: { default: 'Alt+Shift+E' } } },
    permissions: ['storage', 'activeTab', 'scripting'],
    // Demandé cadre par cadre, quand un formulaire vient d'un autre site que la page.
    optional_host_permissions: ['https://*/*'],
    // Un motif d'adresse ne peut pas contenir de port : le navigateur le refuse.
    host_permissions: [`${api.protocol}//${api.hostname}/*`],
    content_security_policy: {
      extension_pages: [
        "default-src 'none'",
        "script-src 'self'",
        "style-src 'self'",
        "img-src 'self'",
        `connect-src ${api.origin} ${GEO}`,
        "form-action 'none'",
        "base-uri 'none'",
        "frame-ancestors 'none'",
      ].join('; '),
    },
    ...(browser === 'firefox' && { browser_specific_settings: {
      gecko: {
        id: 'enunclic@lansanacisse.github.io',
        strict_min_version: '140.0',
        // Données envoyées au serveur Enunclic, annoncées par Firefox à l'installation.
        data_collection_permissions: {
          required: ['personallyIdentifyingInfo', 'authenticationInfo', 'locationInfo', 'websiteContent'],
        },
      } as object,
    } }),
  }),
  vite: () => ({
    define: { __API_URL__: JSON.stringify(api.origin), __GEO_URL__: JSON.stringify(GEO) },
  }),
});
