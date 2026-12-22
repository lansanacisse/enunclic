/** Reconnaît les cases d'un formulaire de candidature. Sans accès à la page : tout se teste. */

export type Kind =
  | 'first_name'
  | 'last_name'
  | 'full_name'
  | 'email'
  | 'phone'
  | 'city'
  | 'linkedin'
  | 'cv'
  | 'letter'
  | 'letter_file'
  /** Réponse à préparer ou à demander. */
  | 'question'
  /** Case à cocher, par exemple des conditions : cochée seulement sur un oui de l'utilisateur. */
  | 'agree'
  /** Laissée à l'utilisateur : fichier inconnu. */
  | 'manual';

export type Control = 'text' | 'long' | 'number' | 'date' | 'choice' | 'many' | 'file' | 'box';

export interface FormField {
  id: number;
  kind: Kind;
  control: Control;
  label: string;
  required: boolean;
  options: string[];
  max: number | null;
  /** L'utilisateur a déjà répondu : on n'y touche pas. */
  filled: boolean;
}

export interface Clues {
  label: string;
  name: string;
  autocomplete: string;
  type: string;
  control: Control;
}

export const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/œ/g, 'oe')
    .replace(/[^a-z0-9]+/g, ' ')
    .trim();

const AUTOCOMPLETE: Record<string, Kind> = {
  'given-name': 'first_name',
  'family-name': 'last_name',
  name: 'full_name',
  email: 'email',
  tel: 'phone',
  'tel-national': 'phone',
  'address-level2': 'city',
};

/** Du plus précis au plus général. Le premier qui convient l'emporte. */
const TEXT_RULES: [Kind, RegExp][] = [
  ['linkedin', /\blinked ?in\b/],
  ['full_name', /\b(nom et prenom|prenom et nom|nom prenom|prenom nom|nom complet|full ?name|your name)\b/],
  ['first_name', /\b(prenom|first ?name|given ?name)\b/],
  ['last_name', /^(votre |your )?(nom( de famille| d usage)?|last ?name|surname|family ?name)$/],
  ['email', /\b(e ?mail|courriel)\b/],
  ['phone', /\b(telephone|tel|portable|phone( number)?|mobile( number)?)$/],
  ['city', /^(votre |your )?(ville|city)( de residence| actuelle)?$/],
];
const LETTER = /\b(lettre|cover ?letter)\b/;
const LETTER_FIELD = /^(votre |your )?(message|motivations?)$|\bmessage (d accompagnement|au recruteur|pour le recruteur)\b/;
const CV = /\b(cv|resume|curriculum)\b/;

export function classify({ label, name, autocomplete, type, control }: Clues): Kind {
  const texts = [plain(label), plain(name.replace(/([a-z])([A-Z])/g, '$1 $2'))].filter(Boolean);
  const matches = (rule: RegExp) => texts.some((text) => rule.test(text));
  if (control === 'box') return 'agree';
  if (control === 'file') return matches(LETTER) ? 'letter_file' : matches(CV) ? 'cv' : 'manual';
  if (control === 'long') return matches(LETTER) || matches(LETTER_FIELD) ? 'letter' : 'question';
  if (control !== 'text') return 'question';
  const known = AUTOCOMPLETE[autocomplete.trim().split(/\s+/).pop() ?? ''];
  if (known) return known;
  if (type === 'email') return 'email';
  if (type === 'tel') return 'phone';
  // Le nom technique aide quand l'intitulé manque, mais ne doit pas le contredire.
  const [first = ''] = texts;
  return TEXT_RULES.find(([, rule]) => rule.test(first))?.[0] ?? 'question';
}

const MONTHS_FIRST = /^(\d{4})-(\d{2})-(\d{2})$/;
const DAY_FIRST = /^(\d{1,2})[/. -](\d{1,2})[/. -](\d{4})$/;

/** Sépare les réponses d'un choix multiple. */
export const AND = '\n';

/** Met une réponse au format de la case. `null` si elle n'y entre pas. */
export function fit(field: Pick<FormField, 'control' | 'options' | 'max'>, answer: string): string | null {
  const text = answer.trim();
  if (!text) return null;
  switch (field.control) {
    case 'choice': {
      const wanted = plain(text);
      return field.options.find((o) => o === text) ?? field.options.find((o) => plain(o) === wanted) ?? null;
    }
    case 'number': {
      // « 62 000 € » donne 62000, mais « 2 ou 3 mois » reste ambigu.
      const numbers = text.replace(/(\d)[\s\u00a0\u202f.](?=\d{3}(\D|$))/g, '$1').match(/\d+(?:[.,]\d+)?/g) ?? [];
      const [only] = numbers;
      if (numbers.length !== 1 || !only) return null;
      return /\d\s*k/i.test(text) ? String(Number(only.replace(',', '.')) * 1000) : only.replace(',', '.');
    }
    case 'date': {
      if (MONTHS_FIRST.test(text)) return text;
      const [, day = '', month = '', year = ''] = DAY_FIRST.exec(text) ?? [];
      if (!year || Number(month) > 12 || Number(day) > 31) return null;
      return `${year}-${month.padStart(2, '0')}-${day.padStart(2, '0')}`;
    }
    case 'many': {
      const picked = text.split(AND);
      return picked.every((item) => field.options.includes(item)) ? text : null;
    }
    case 'file':
    case 'box':
      return null;
    default:
      return field.max && text.length > field.max ? null : text;
  }
}
