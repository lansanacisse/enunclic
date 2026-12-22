import type { Request } from '../lib/protocol';
import { Server } from '../lib/server';
import { Session, type Store } from '../lib/session';

const store = (area: 'local' | 'session'): Store => ({
  get: async (key) => (await browser.storage[area].get(key))[key],
  set: (key, value) => browser.storage[area].set({ [key]: value }),
  remove: (key) => browser.storage[area].remove(key),
});

export default defineBackground(() => {
  const session = new Session(store('session'), store('local'), __API_URL__);
  const server = new Server(session, __API_URL__, __GEO_URL__);

  browser.runtime.onMessage.addListener((request: Request, sender, respond) => {
    // Seules les pages de l'extension sont écoutées, jamais une page web.
    if (sender.id !== browser.runtime.id || !sender.url?.startsWith(browser.runtime.getURL('/'))) {
      return;
    }
    server.handle(request).then(respond);
    return true;
  });

  if (import.meta.env.CHROME) {
    void browser.sidePanel.setPanelBehavior({ openPanelOnActionClick: true });
    return;
  }
  browser.action.onClicked.addListener(() => {
    const sidebar = (browser as unknown as { sidebarAction?: { toggle(): Promise<void> } }).sidebarAction;
    void sidebar?.toggle();
  });
});
