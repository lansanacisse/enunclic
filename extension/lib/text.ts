import type { FactContent } from './client';

export interface Finding {
  kind: string;
  excerpt: string;
  sentence: string;
}

export interface Segment {
  text: string;
  finding: Finding | null;
}

/** Découpe une lettre pour surligner les phrases que le profil ne justifie pas. */
export function highlight(letter: string, findings: Finding[]): Segment[] {
  const segments: Segment[] = [];
  let rest = letter;
  while (rest) {
    let next: { at: number; finding: Finding } | null = null;
    for (const finding of findings) {
      const at = finding.sentence ? rest.indexOf(finding.sentence) : -1;
      if (at >= 0 && (!next || at < next.at)) next = { at, finding };
    }
    if (!next) {
      segments.push({ text: rest, finding: null });
      break;
    }
    if (next.at > 0) segments.push({ text: rest.slice(0, next.at), finding: null });
    segments.push({ text: next.finding.sentence, finding: next.finding });
    rest = rest.slice(next.at + next.finding.sentence.length);
  }
  return segments;
}

const euros = new Intl.NumberFormat('fr-FR', { maximumFractionDigits: 0 });

export function salary(min?: number | null, max?: number | null): string | null {
  const k = (value: number) => `${euros.format(value / 1000)}`;
  if (min && max) return min === max ? `${k(min)} k€` : `${k(min)} à ${k(max)} k€`;
  if (min) return `dès ${k(min)} k€`;
  if (max) return `jusqu’à ${k(max)} k€`;
  return null;
}

/** « 2026-03 » devient « mars 2026 », « 2026 » reste « 2026 ». */
export function month(value: string): string {
  const [year = '', number] = value.split('-');
  if (!number) return year;
  const name = new Date(Date.UTC(2000, Number(number) - 1, 1)).toLocaleDateString('fr-FR', {
    month: 'long',
    timeZone: 'UTC',
  });
  return `${name} ${year}`;
}

export function day(value: string): string {
  // Une date seule n'a pas de fuseau : on la lit à midi pour ne pas changer de jour.
  const date = new Date(value.length === 10 ? `${value}T12:00:00` : value);
  return date.toLocaleDateString('fr-FR', { day: 'numeric', month: 'long' });
}

export function describeFact(content: FactContent): { title: string; detail: string } {
  switch (content.kind) {
    case 'experience':
      return {
        title: `${content.title}, ${content.company}`,
        detail: [content.location, `${month(content.start)} à ${content.end ? month(content.end) : 'aujourd’hui'}`]
          .filter(Boolean)
          .join(', '),
      };
    case 'achievement':
      return { title: content.text, detail: '' };
    case 'education':
      return { title: content.degree, detail: [content.school, content.year].filter(Boolean).join(', ') };
    case 'skill':
      return { title: content.name, detail: '' };
    case 'language':
      return { title: content.name, detail: content.level };
    case 'certification':
      return { title: content.name, detail: [content.issuer, content.year].filter(Boolean).join(', ') };
  }
}

const LABELS: Record<string, string> = {
  preparing: 'En préparation',
  to_review: 'À relire',
  approved: 'Prête à envoyer',
  sent: 'Envoyée',
  interview: 'Entretien',
  offer_received: 'Proposition reçue',
  declined: 'Refusée',
  withdrawn: 'Abandonnée',
  failed: 'Échec de la préparation',
  cdi: 'CDI',
  cdd: 'CDD',
  interim: 'Intérim',
  freelance: 'Freelance',
  alternance: 'Alternance',
  stage: 'Stage',
  autre: 'Autre',
  sur_site: 'Sur site',
  hybride: 'Hybride',
  total: 'Télétravail total',
  france_travail: 'France Travail',
  apec: 'Apec',
  wttj: 'Welcome to the Jungle',
  hellowork: 'Hellowork',
  email: 'Alerte e-mail',
  page: 'le site de l’offre',
  contract: 'contrat',
  remote: 'télétravail',
  location: 'lieu',
  salary: 'salaire',
  company: 'entreprise',
};
export const label = (key: string) => LABELS[key] ?? key;

const FAILURES: Record<string, string> = {
  chatgpt_expired: 'Votre session ChatGPT a pris fin. Reconnectez-vous dans les réglages, puis réessayez.',
  chatgpt_limit: 'La limite de votre forfait ChatGPT est atteinte. Attendez, ou revenez à l’IA d’Enunclic dans les réglages.',
  no_text_in_pdf: 'Ce PDF ne contient pas de texte, c’est sans doute un CV scanné. Exportez-le depuis votre traitement de texte.',
  unreadable_pdf: 'Ce PDF n’a pas pu être lu. Réexportez-le, puis réessayez.',
  consent_required: 'Votre accord pour l’IA est nécessaire. Activez-le dans les réglages.',
  daily_quota: 'La limite du jour est atteinte. Réessayez demain.',
  ai_disabled: 'Le modèle de langage n’est pas configuré sur le serveur.',
  ai_failed: 'Le modèle de langage n’a pas répondu correctement. Réessayez.',
  offer_removed: 'L’offre a été retirée entre-temps.',
  no_confirmed_fact: 'Confirmez d’abord au moins un élément de votre profil.',
};
export const failure = (code: string | null | undefined) =>
  FAILURES[code ?? ''] ?? 'La préparation a échoué. Réessayez.';
