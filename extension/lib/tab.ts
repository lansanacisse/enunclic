/** Accès du panneau à l'onglet désigné par un clic sur l'icône. */
import type { Filled, Filling, PageScan } from './page';
import { siteOf } from './sites';

export type Page =
  /** Aucun onglet désigné, ou accès terminé : l'utilisateur doit cliquer sur l'icône. */
  | { state: 'none' }
  | { state: 'closed'; site: string; url: string }
  /** `site` est renseigné quand l'annonce ne peut pas être lue, seulement le formulaire. */
  | { state: 'read'; tab: number; frame: number; scan: PageScan; site: string | null };

export const TARGET = 'target';

type InPage = {
  enunclic: {
    scan: (withOffer: boolean) => Promise<PageScan>;
    fill: (token: string, items: Filling[]) => Promise<Filled>;
    showSend: (token: string) => boolean;
  };
};

export async function readPage(): Promise<Page> {
  const tab = (await browser.storage.session.get(TARGET))[TARGET] as { id: number } | undefined;
  if (!tab) return { state: 'none' };
  try {
    // L'adresse n'est visible que si le clic a donné accès à cet onglet.
    const { url } = await browser.tabs.get(tab.id);
    if (!url || !/^https?:/.test(url)) return { state: 'none' };
    // Vérifié avant de lire quoi que ce soit.
    const site = siteOf(url);
    if (site?.access === 'none') return { state: 'closed', site: site.name, url };
    // Le navigateur ne laisse entrer que dans les cadres autorisés.
    const target = { tabId: tab.id, allFrames: true };
    await browser.scripting.executeScript({ target, files: ['/assist.js'] });
    const frames = await browser.scripting.executeScript({
      target,
      func: (withOffer: boolean) => (globalThis as unknown as Partial<InPage>).enunclic?.scan(withOffer) ?? null,
      args: [!site],
    });
    const scans = frames.flatMap(({ frameId, result }) => (result ? [{ frame: frameId, scan: result as PageScan }] : []));
    const main = scans.find((item) => item.frame === 0);
    if (!main) return { state: 'none' };
    // Le formulaire peut être dans un cadre, l'annonce autour.
    const best = scans.reduce((a, b) => (b.scan.score > a.scan.score ? b : a), main);
    const scan = { ...best.scan, url: main.scan.url, offer: main.scan.offer ?? best.scan.offer };
    return { state: 'read', tab: tab.id, frame: best.frame, scan, site: site?.name ?? null };
  } catch {
    return { state: 'none' };
  }
}

type Read = Extract<Page, { state: 'read' }>;
const place = (page: Read) => ({ tabId: page.tab, frameIds: [page.frame] });

export async function fillPage(page: Read, items: Filling[]): Promise<Filled> {
  try {
    const [frame] = await browser.scripting.executeScript({
      target: place(page),
      func: (token: string, items: Filling[]) => (globalThis as unknown as Partial<InPage>).enunclic?.fill(token, items) ?? null,
      args: [page.scan.token, items],
    });
    return (frame?.result as Filled | null | undefined) ?? { stale: true };
  } catch {
    return { stale: true };
  }
}

export async function showSend(page: Read): Promise<boolean> {
  try {
    const [frame] = await browser.scripting.executeScript({
      target: place(page),
      func: (token: string) => (globalThis as unknown as Partial<InPage>).enunclic?.showSend(token) ?? false,
      args: [page.scan.token],
    });
    if (frame?.result) await browser.tabs.update(page.tab, { active: true });
    return !!frame?.result;
  } catch {
    return false;
  }
}

/** Un motif d'adresse ne peut pas contenir de port : Firefox le refuse. */
const frameSite = (url: string) => ({ origins: [`https://${new URL(url).hostname}/*`] });

/** Accès au cadre d'un autre site, demandé par le navigateur à l'utilisateur. À appeler pendant un clic. */
export const allowFrame = (url: string) => browser.permissions.request(frameSite(url));
export const isFrameAllowed = (url: string) => browser.permissions.contains(frameSite(url));

/** Prévient à chaque nouveau clic sur l'icône. */
export function onTarget(listener: () => void): () => void {
  const changed = (changes: Record<string, unknown>, area: string) => {
    if (area === 'session' && TARGET in changes) listener();
  };
  browser.storage.onChanged.addListener(changed);
  return () => browser.storage.onChanged.removeListener(changed);
}
