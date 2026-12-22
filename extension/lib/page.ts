/**
 * Code exécuté dans la page affichée, et seulement après un clic sur l'icône d'Enunclic.
 *
 * Il lit l'offre et le formulaire, puis remplit les cases sur demande. Il ne clique jamais sur un
 * bouton et n'envoie jamais le formulaire. Il ne transmet rien : le panneau reçoit le résultat.
 */
import { type Control, type FormField, classify, plain } from './fields';

export interface PageOffer {
  title: string;
  company: string;
  location: string;
  description: string;
}

export interface PageScan {
  /** Relie un remplissage à la lecture qui l'a précédé. */
  token: string;
  url: string;
  /** Absente si la page ne ressemble pas à une annonce. */
  offer: PageOffer | null;
  fields: FormField[];
  /** Le formulaire est peut-être dans un cadre d'un autre site, invisible d'ici. */
  frame: string | null;
}

export interface Filling {
  id: number;
  value?: string;
  file?: { base64: string; name: string };
}

export type Filled = { stale: true } | { stale: false; done: number[]; failed: number[] };

type Target = HTMLElement | HTMLInputElement[];
/** Dernières lectures : le panneau et l'onglet d'Enunclic peuvent lire la même page. */
const scans = new Map<string, Target[]>();
const KEPT = 4;

const MAX_TEXT = 20_000;
const tidy = (text: string | null | undefined) => (text ?? '').replace(/[ \t\u00a0]+/g, ' ').replace(/\s*\n\s*/g, '\n').trim();
const line = (text: string | null | undefined, max: number) => tidy(text).replace(/\s+/g, ' ').slice(0, max);

/** Tous les éléments, y compris dans les composants web ouverts. */
function* deep(root: Document | ShadowRoot): Generator<HTMLElement> {
  for (const element of root.querySelectorAll<HTMLElement>('*')) {
    yield element;
    if (element.shadowRoot) yield* deep(element.shadowRoot);
  }
}

// ---- Offre ----

interface Posting {
  title?: unknown;
  description?: unknown;
  hiringOrganization?: { name?: unknown } | string;
  jobLocation?: unknown;
}

/** Beaucoup de sites décrivent l'offre dans la page pour les moteurs de recherche. */
function posting(): Posting | null {
  for (const script of document.querySelectorAll('script[type="application/ld+json"]')) {
    try {
      const queue: unknown[] = [JSON.parse(script.textContent ?? '')];
      while (queue.length) {
        const item = queue.shift();
        if (Array.isArray(item)) queue.push(...item);
        else if (item && typeof item === 'object') {
          const type = (item as Record<string, unknown>)['@type'];
          if (type === 'JobPosting' || (Array.isArray(type) && type.includes('JobPosting'))) return item as Posting;
          queue.push((item as Record<string, unknown>)['@graph']);
        }
      }
    } catch {
      // Bloc illisible : on lira le texte affiché.
    }
  }
  return null;
}

/** Texte d'un fragment HTML. `DOMParser` n'exécute rien et ne charge rien. */
function textOf(html: string): string {
  const spaced = html.replace(/<(br|\/p|\/li|\/h\d|\/div)\b[^>]*>/gi, '$&\n');
  return tidy(new DOMParser().parseFromString(spaced, 'text/html').body.textContent);
}

function readOffer(): PageOffer | null {
  const found = posting();
  const text = (value: unknown) => (typeof value === 'string' ? value : '');
  const heading = line(document.querySelector('h1')?.innerText, 200);
  if (found && text(found.description)) {
    const company = typeof found.hiringOrganization === 'object' ? found.hiringOrganization?.name : found.hiringOrganization;
    const place = [found.jobLocation].flat()[0] as { address?: { addressLocality?: unknown } } | undefined;
    // La description est parfois du HTML échappé.
    const once = textOf(text(found.description));
    return {
      title: line(textOf(text(found.title)), 200) || heading,
      company: line(textOf(text(company)), 160),
      location: line(text(place?.address?.addressLocality), 160),
      description: (/<\w+[^>]*>/.test(once) ? textOf(once) : once).slice(0, MAX_TEXT),
    };
  }
  const zone = document.querySelector<HTMLElement>('main, article, [role=main]') ?? document.body;
  const description = tidy(zone.innerText).slice(0, MAX_TEXT);
  const site = document.querySelector<HTMLMetaElement>('meta[property="og:site_name"]')?.content;
  if (!heading || description.length < 400) return null;
  return { title: heading, company: line(site, 160), location: '', description };
}

// ---- Formulaire ----

const IGNORED_TYPES = ['hidden', 'submit', 'button', 'reset', 'image', 'password', 'search', 'color', 'range'];
const IGNORED_NAMES = /captcha|csrf|honeypot|newsletter/i;

/** Une case cachée est souvent un piège à robots : la remplir ferait rejeter la candidature. */
function visible(element: HTMLElement): boolean {
  const box = element.getBoundingClientRect();
  if (box.width < 2 || box.height < 2 || box.right + scrollX < 0 || box.bottom + scrollY < 0) return false;
  return element.checkVisibility({ opacityProperty: true, visibilityProperty: true });
}

function byIds(element: HTMLElement, attribute: string): string {
  const root = element.getRootNode() as Document | ShadowRoot;
  const ids = element.getAttribute(attribute)?.split(/\s+/) ?? [];
  return ids.map((id) => root.getElementById(id)?.textContent ?? '').join(' ');
}

/** Intitulé sans l'astérisque ni les mentions « obligatoire ». */
const cleanLabel = (raw: string) =>
  line(raw, 600).replace(/\((obligatoire|required|facultatif|optionnel|optional)\)/gi, '').replace(/[\s*:]+$/, '').replace(/^\*\s*/, '').trim().slice(0, 500);

/** Texte d'une étiquette, sans celui des cases qu'elle contient. */
function labelText(label: Element): string {
  const copy = label.cloneNode(true) as Element;
  copy.querySelectorAll('select, textarea, input, button, script, style').forEach((child) => child.remove());
  return copy.textContent ?? '';
}

function labelOf(element: HTMLElement): string {
  const { labels } = element as HTMLInputElement;
  const candidates = [
    () => byIds(element, 'aria-labelledby'),
    () => [...(labels ?? [])].map(labelText).join(' '),
    () => element.getAttribute('aria-label') ?? '',
    () => before(element),
    () => element.getAttribute('placeholder') ?? '',
    () => element.title,
    () => (element.getAttribute('name') ?? '').replace(/[_\-[\].]+/g, ' '),
  ];
  for (const candidate of candidates) {
    const text = cleanLabel(candidate());
    if (text.length >= 2) return text;
  }
  return '';
}

/** Texte placé juste avant la case, quand le site n'a pas relié l'étiquette. */
function before(element: HTMLElement): string {
  let node: Element | null = element;
  for (let level = 0; node && level < 3; level++, node = node.parentElement) {
    let sibling = node.previousElementSibling;
    while (sibling) {
      if (sibling.matches('input, select, textarea') || sibling.querySelector('input, select, textarea')) return '';
      const text = tidy((sibling as HTMLElement).innerText);
      if (text) return text.length <= 300 ? text : '';
      sibling = sibling.previousElementSibling;
    }
  }
  return '';
}

function groupLabel(radios: HTMLInputElement[]): string {
  const [first] = radios;
  if (!first) return '';
  const group = first.closest<HTMLElement>('fieldset, [role=radiogroup], [role=group]');
  if (group) {
    const legend = group.querySelector('legend');
    const text = cleanLabel(byIds(group, 'aria-labelledby') || legend?.textContent || group.getAttribute('aria-label') || '');
    if (text.length >= 2) return text;
  }
  let common: HTMLElement | null = first.parentElement;
  while (common && !radios.every((radio) => common?.contains(radio))) common = common.parentElement;
  return common ? cleanLabel(before(common.firstElementChild instanceof HTMLElement ? common.firstElementChild : common) || before(common)) : '';
}

const optionLabel = (radio: HTMLInputElement) => cleanLabel([...(radio.labels ?? [])].map(labelText).join(' ') || radio.value);

/** « Choisissez » n'est pas une réponse. */
const realOptions = (select: HTMLSelectElement) =>
  [...select.options].filter((o) => !o.disabled && o.value !== '' && !/^(-+|(veuillez )?(selectionne|choisi)\w*.*|select.*|please select.*)$/.test(plain(o.text) || '-'));

interface Found {
  field: Omit<FormField, 'id'>;
  target: Target;
  form: Element | null;
}

function inspect(element: HTMLElement, radiosSeen: Set<string>): Found | null {
  const form = element.closest('form');
  if (element.isContentEditable && element.getAttribute('role') === 'textbox') {
    if (!visible(element)) return null;
    const label = labelOf(element);
    const kind = classify({ label, name: '', autocomplete: '', type: '', control: 'long' });
    return { form, target: element, field: { kind, control: 'long', label, required: element.getAttribute('aria-required') === 'true', options: [], max: null, filled: !!tidy(element.innerText) } };
  }
  if (!(element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement || element instanceof HTMLSelectElement)) return null;
  const type = element instanceof HTMLInputElement ? element.type : '';
  if (element.disabled || IGNORED_TYPES.includes(type) || IGNORED_NAMES.test(`${element.name} ${element.id}`)) return null;
  if (!(element instanceof HTMLSelectElement) && element.readOnly) return null;
  if (element.closest('[role=search], nav, footer')) return null;

  if (type === 'radio') {
    const radio = element as HTMLInputElement;
    const root = radio.form ?? (radio.getRootNode() as Document | ShadowRoot);
    const radios = [...root.querySelectorAll<HTMLInputElement>('input[type=radio]')].filter((r) => r.name === radio.name && !r.disabled);
    if (!radio.name || radiosSeen.has(radio.name)) return null;
    radiosSeen.add(radio.name);
    if (!radios.some((r) => visible(r) || [...(r.labels ?? [])].some(visible))) return null;
    const label = groupLabel(radios) || radio.name;
    return { form, target: radios, field: { kind: 'question', control: 'choice', label, required: radios.some((r) => r.required), options: radios.map(optionLabel), max: null, filled: radios.some((r) => r.checked) } };
  }

  const shown = visible(element) || ((type === 'file' || type === 'checkbox') && [...(element.labels ?? [])].some(visible));
  // Un champ de fichier est presque toujours caché derrière un joli bouton.
  if (!shown && !(type === 'file' && element.parentElement && visible(element.parentElement))) return null;
  const control: Control =
    element instanceof HTMLTextAreaElement ? 'long'
      : element instanceof HTMLSelectElement ? 'choice'
        : type === 'file' ? 'file'
          : type === 'checkbox' ? 'box'
            : type === 'number' ? 'number'
              : type === 'date' ? 'date' : 'text';
  if (element instanceof HTMLSelectElement && element.multiple) return null;
  const label = labelOf(element);
  const kind = classify({ label, name: element.name || element.id, autocomplete: element.getAttribute('autocomplete') ?? '', type, control });
  const options = element instanceof HTMLSelectElement ? realOptions(element) : [];
  const filled =
    element instanceof HTMLSelectElement ? options.some((o) => o.selected)
      : type === 'checkbox' ? (element as HTMLInputElement).checked
        : type === 'file' ? !!(element as HTMLInputElement).files?.length
          : !!element.value.trim();
  const max = element instanceof HTMLSelectElement || element.maxLength < 1 ? null : element.maxLength;
  return {
    form,
    target: element,
    field: { kind, control, label, required: element.required || element.getAttribute('aria-required') === 'true', options: options.map((o) => line(o.text, 200)), max, filled },
  };
}

/** Garde le formulaire de candidature, pas la recherche ni l'inscription à une lettre d'information. */
function readForm(): Found[] {
  const seen = new Set<string>();
  const groups = new Map<Element | null, Found[]>();
  for (const element of deep(document)) {
    const found = inspect(element, seen);
    if (found && found.field.label) groups.set(found.form, [...(groups.get(found.form) ?? []), found]);
  }
  const score = (items: Found[]) =>
    items.reduce((sum, { field }) => sum + (field.kind === 'cv' ? 5 : field.kind === 'letter' ? 3 : ['question', 'manual'].includes(field.kind) ? 0.5 : 2), 0);
  let best: Found[] = [];
  for (const [form, items] of groups) {
    // Une page de connexion n'est pas une candidature.
    const login = form?.querySelector('input[type=password]') && items.length <= 3;
    if (!login && score(items) > score(best)) best = items;
  }
  return score(best) >= 4 ? best : [];
}

function outsideFrame(): string | null {
  for (const frame of document.querySelectorAll('iframe')) {
    if (!visible(frame) || frame.clientHeight < 250) continue;
    try {
      const url = new URL(frame.src);
      if (url.protocol === 'https:' && url.origin !== location.origin) return url.href;
    } catch {
      // Cadre sans adresse.
    }
  }
  return null;
}

export function scan(): PageScan {
  const found = readForm();
  const token = crypto.randomUUID();
  scans.set(token, found.map((item) => item.target));
  for (const old of [...scans.keys()].slice(0, -KEPT)) scans.delete(old);
  return {
    token,
    url: location.href,
    offer: readOffer(),
    fields: found.map((item, id) => ({ id, ...item.field })),
    frame: found.length ? null : outsideFrame(),
  };
}

// ---- Remplissage ----

const notify = (element: HTMLElement, ...events: string[]) =>
  events.forEach((name) => element.dispatchEvent(new Event(name, { bubbles: true, composed: true })));

function put(target: Target, item: Filling): boolean {
  if (Array.isArray(target)) {
    const radio = target.find((r) => optionLabel(r) === item.value);
    if (!radio?.isConnected) return false;
    // Un clic sur un choix ne valide rien, et certains sites n'écoutent que lui.
    radio.click();
    return radio.checked;
  }
  if (!target.isConnected) return false;
  if (item.file) {
    if (!(target instanceof HTMLInputElement) || target.type !== 'file') return false;
    const bytes = Uint8Array.from(atob(item.file.base64), (c) => c.charCodeAt(0));
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], item.file.name, { type: 'application/pdf' }));
    target.files = transfer.files;
    notify(target, 'input', 'change');
    return target.files?.length === 1;
  }
  const value = item.value ?? '';
  target.focus({ preventScroll: true });
  if (target instanceof HTMLSelectElement) {
    const option = realOptions(target).find((o) => line(o.text, 200) === value);
    if (!option) return false;
    target.value = option.value;
    notify(target, 'input', 'change');
  } else if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
    target.value = value;
    notify(target, 'input', 'change');
  } else {
    getSelection()?.selectAllChildren(target);
    document.execCommand('insertText', false, value);
  }
  target.blur();
  if (target instanceof HTMLSelectElement) return target.selectedOptions[0] ? line(target.selectedOptions[0].text, 200) === value : false;
  const now = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement ? target.value : target.innerText;
  // Un site peut remettre en forme un numéro de téléphone : seul le contenu compte.
  return plain(now).replace(/ /g, '').includes(plain(value).replace(/ /g, '').slice(0, 200));
}

const mark = (target: Target) => {
  for (const element of [target].flat()) {
    // Case cachée derrière un bouton : on entoure son étiquette.
    const labels = [...((element as HTMLInputElement).labels ?? [])];
    const shown = visible(element) ? element : labels.find(visible);
    shown?.style.setProperty('outline', '2px solid #d9930d');
    shown?.style.setProperty('outline-offset', '2px');
  }
};

export function fill(token: string, items: Filling[]): Filled {
  const targets = scans.get(token);
  // Un site d'une seule page peut avoir remplacé le formulaire sans se recharger.
  if (!targets || (targets.length > 0 && !targets.some((target) => [target].flat()[0]?.isConnected))) return { stale: true };
  const done: number[] = [];
  const failed: number[] = [];
  for (const item of items) {
    const target = targets[item.id];
    let ok = false;
    try {
      ok = !!target && put(target, item);
    } catch {
      ok = false;
    }
    if (ok && target) mark(target);
    (ok ? done : failed).push(item.id);
  }
  return { stale: false, done, failed };
}
