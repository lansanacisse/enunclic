import type { Request } from '../lib/protocol';
import { Server } from '../lib/server';
import { Session, type Store } from '../lib/session';
import { TARGET } from '../lib/tab';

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

  // Ouvrir le panneau soi-même, plutôt que de le confier à Chrome, donne aussi accès à l'onglet.
  if (import.meta.env.CHROME) void browser.sidePanel.setPanelBehavior({ openPanelOnActionClick: false });
  browser.action.onClicked.addListener((tab) => {
    // D'abord le panneau : le navigateur n'accepte de l'ouvrir que pendant le clic.
    if (import.meta.env.CHROME) {
      void browser.sidePanel.open({ windowId: tab.windowId });
    } else {
      void (browser as unknown as { sidebarAction: { open(): Promise<void> } }).sidebarAction.open();
    }
    if (tab.id !== undefined) {
      void browser.storage.session.set({ [TARGET]: { id: tab.id, at: Date.now() } });
    }
  });
});
