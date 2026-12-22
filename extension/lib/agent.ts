/** Ce que l'agent sait et ce qu'il lui manque. Sans interface ni réseau : tout se teste. */
import type { Answer, FillData, Identity, Question } from './client';
import { type Control, type FormField, fit, plain } from './fields';
import type { Filled, Filling } from './page';

/** Au-delà, la liste reste dans la page : « pays » n'a pas à partir au serveur. */
const MAX_OPTIONS = 60;

/** Questions à confier au serveur, dans l'ordre du formulaire. */
export function questionsOf(fields: FormField[]): Question[] {
  const found = new Map<string, Question>();
  for (const field of fields) {
    if (field.kind !== 'question' || field.filled || found.has(field.label)) continue;
    found.set(field.label, {
      label: field.label,
      options: field.options.length <= MAX_OPTIONS ? [...new Set(field.options.filter(Boolean))] : [],
    });
  }
  return [...found.values()].slice(0, 40);
}

export interface Ask {
  label: string;
  control: Control;
  options: string[];
  required: boolean;
  /** La réponse n'est ni envoyée ni conservée. */
  private: boolean;
  /** Va dans le profil plutôt que dans la candidature. */
  identity: 'phone' | 'city' | 'linkedin' | null;
  /** Réponse connue, mais qui n'entre pas dans la case. */
  refused: string | null;
}

export interface Known {
  identity: Identity;
  answers: Answer[];
  /** Réponses gardées dans le panneau, par intitulé. */
  local: Record<string, string>;
  skipped: string[];
}

const linkedin = (identity: Identity) => identity.links?.find((link) => link.includes('linkedin.')) ?? null;

/** Ce que l'agent doit encore demander, dans l'ordre du formulaire. */
export function missing(fields: FormField[], known: Known): Ask[] {
  const asks: Ask[] = [];
  const seen = new Set<string>();
  for (const field of fields) {
    const { kind, label, control, options, required } = field;
    if (field.filled || known.skipped.includes(label) || seen.has(label)) continue;
    seen.add(label);
    const ask = { label, control, options, required, private: false, identity: null, refused: null };
    if (kind === 'phone' || kind === 'city' || kind === 'linkedin') {
      const value = kind === 'linkedin' ? linkedin(known.identity) : known.identity[kind];
      if (!value) asks.push({ ...ask, identity: kind });
    } else if (kind === 'question') {
      const answer = known.answers.find((item) => item.question === label);
      const value = known.local[label] ?? answer?.answer;
      if (value && fit(field, value) !== null) continue;
      asks.push({ ...ask, private: answer?.private ?? false, refused: value ?? null });
    }
  }
  return asks;
}

export interface Todo {
  label: string;
  /** Texte à copier, s'il y en a un. */
  text: string | null;
  why: string;
}

/** Contenu de chaque case, et ce qui restera à la main. */
export function filling(
  fields: FormField[],
  data: Pick<FillData, 'identity' | 'email' | 'letter' | 'answers'>,
  local: Record<string, string>,
  cv: { base64: string; name: string } | null,
): { items: Filling[]; todo: Todo[] } {
  const items: Filling[] = [];
  const todo: Todo[] = [];
  const { identity } = data;
  for (const field of fields) {
    const { id, label, kind } = field;
    if (field.filled) continue;
    if (kind === 'manual') {
      const box = field.control === 'box';
      todo.push({
        label,
        text: !box && /lettre|letter/.test(plain(label)) ? data.letter : null,
        why: box ? 'case à cocher vous-même' : 'fichier à joindre vous-même',
      });
      continue;
    }
    if (kind === 'cv') {
      if (cv) items.push({ id, file: cv });
      else todo.push({ label, text: null, why: 'CV à joindre vous-même' });
      continue;
    }
    const values: Record<Exclude<typeof kind, 'cv' | 'manual'>, string | null | undefined> = {
      first_name: identity.first_name,
      last_name: identity.last_name,
      full_name: [identity.first_name, identity.last_name].filter(Boolean).join(' '),
      email: data.email,
      phone: identity.phone,
      city: identity.city,
      linkedin: linkedin(identity),
      letter: data.letter,
      question: local[label] ?? data.answers.find((item) => item.question === label)?.answer,
    };
    const raw = values[kind];
    const value = raw ? fit(field, raw) : null;
    if (value !== null) items.push({ id, value });
    else if (raw) todo.push({ label, text: raw, why: field.max ? `${field.max} caractères au plus` : 'réponse à adapter' });
    else if (field.required) todo.push({ label, text: null, why: 'sans réponse' });
  }
  return { items, todo };
}

/** Ajoute ce que la page a refusé à la liste des choses à faire. */
export function afterFill(fields: FormField[], items: Filling[], todo: Todo[], result: Filled & { stale: false }): Todo[] {
  const refused = result.failed.flatMap((id) => {
    const field = fields.find((f) => f.id === id);
    const value = items.find((item) => item.id === id)?.value ?? null;
    return field ? [{ label: field.label, text: value, why: 'la page a refusé cette réponse' }] : [];
  });
  return [...refused, ...todo];
}
