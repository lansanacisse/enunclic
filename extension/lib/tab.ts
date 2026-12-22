/** Accès du panneau à l'onglet désigné par un clic sur l'icône. */
import type { Filled, Filling, PageScan } from './page';
import { closedSite } from './sites';

export type Page =
  /** Aucun onglet désigné, ou accès terminé : l'utilisateur doit cliquer sur l'icône. */
  | { state: 'none' }
  | { state: 'closed'; site: string; url: string }
  | { state: 'read'; tab: number; scan: PageScan };

export const TARGET = 'target';

type InPage = { enunclic: { scan: () => PageScan; fill: (token: string, items: Filling[]) => Filled } };

export async function readPage(): Promise<Page> {
  const tab = (await browser.storage.session.get(TARGET))[TARGET] as { id: number } | undefined;
  if (!tab) return { state: 'none' };
  try {
    // L'adresse n'est visible que si le clic a donné accès à cet onglet.
    const { url } = await browser.tabs.get(tab.id);
    if (!url || !/^https?:/.test(url)) return { state: 'none' };
    // Vérifié avant de lire quoi que ce soit.
    const site = closedSite(url);
    if (site) return { state: 'closed', site, url };
    await browser.scripting.executeScript({ target: { tabId: tab.id }, files: ['/assist.js'] });
    const [frame] = await browser.scripting.executeScript({
      target: { tabId: tab.id },
      func: () => (globalThis as unknown as InPage).enunclic.scan(),
    });
    return frame?.result ? { state: 'read', tab: tab.id, scan: frame.result } : { state: 'none' };
  } catch {
    return { state: 'none' };
  }
}

export async function fillPage(tab: number, token: string, items: Filling[]): Promise<Filled> {
  try {
    const [frame] = await browser.scripting.executeScript({
      target: { tabId: tab },
      func: (token: string, items: Filling[]) => (globalThis as unknown as Partial<InPage>).enunclic?.fill(token, items) ?? null,
      args: [token, items],
    });
    return frame?.result ?? { stale: true };
  } catch {
    return { stale: true };
  }
}

/** Prévient à chaque nouveau clic sur l'icône. */
export function onTarget(listener: () => void): () => void {
  const changed = (changes: Record<string, unknown>, area: string) => {
    if (area === 'session' && TARGET in changes) listener();
  };
  browser.storage.onChanged.addListener(changed);
  return () => browser.storage.onChanged.removeListener(changed);
}
