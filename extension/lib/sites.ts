/**
 * Sites dont les conditions interdisent les outils automatisés ou la copie des annonces.
 * Enunclic n'y lit et n'y remplit rien sans accord écrit. Le serveur tient la même liste.
 */
const CLOSED: Record<string, string> = {
  'apec.fr': 'Apec',
  'welcometothejungle.com': 'Welcome to the Jungle',
  'hellowork.com': 'HelloWork',
  'linkedin.com': 'LinkedIn',
  'indeed.com': 'Indeed',
  'indeed.fr': 'Indeed',
};

/** Nom du site s'il est fermé à Enunclic, sinon `null`. */
export function closedSite(url: string): string | null {
  let host: string;
  try {
    host = new URL(url).hostname;
  } catch {
    return null;
  }
  const site = Object.keys(CLOSED).find((name) => host === name || host.endsWith(`.${name}`));
  return site ? (CLOSED[site] ?? null) : null;
}
