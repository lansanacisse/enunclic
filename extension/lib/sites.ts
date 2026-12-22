/**
 * Règles particulières de quelques sites. Partout ailleurs, Enunclic lit l'offre et remplit le formulaire.
 *
 * - `form` : le formulaire se remplit, mais l'annonce se colle à la main, car leurs conditions
 *   interdisent de copier les offres (Apec, article 7.4) ou n'ont pas pu être vérifiées.
 * - `none` : LinkedIn interdit les extensions qui automatisent des actions sur ses pages.
 *
 * Le serveur refuse de son côté les annonces lues sur ces sites (`crates/infra/src/offer_url.rs`).
 */
export interface Site {
  name: string;
  access: 'form' | 'none';
}

const SITES: Record<string, Site> = {
  'apec.fr': { name: 'Apec', access: 'form' },
  'welcometothejungle.com': { name: 'Welcome to the Jungle', access: 'form' },
  'hellowork.com': { name: 'HelloWork', access: 'form' },
  'indeed.com': { name: 'Indeed', access: 'form' },
  'indeed.fr': { name: 'Indeed', access: 'form' },
  'linkedin.com': { name: 'LinkedIn', access: 'none' },
};

export function siteOf(url: string): Site | null {
  let host: string;
  try {
    host = new URL(url).hostname;
  } catch {
    return null;
  }
  const site = Object.keys(SITES).find((name) => host === name || host.endsWith(`.${name}`));
  return site ? (SITES[site] ?? null) : null;
}

/** Page de connexion d'OpenAI. Une adresse locale n'est admise que pour les essais. */
export function isSignInPage(url: string): boolean {
  try {
    const { origin, protocol, hostname } = new URL(url);
    return origin === 'https://auth.openai.com' || (protocol === 'http:' && hostname === '127.0.0.1');
  } catch {
    return false;
  }
}
