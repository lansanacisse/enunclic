import { fill, scan, showSend } from '../lib/page';

/** Placé dans la page après un clic sur l'icône, dans un espace que le site ne voit pas. */
export default defineUnlistedScript(() => {
  (globalThis as unknown as { enunclic: unknown }).enunclic ??= { scan, fill, showSend };
});
