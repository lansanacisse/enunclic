import { describe, expect, it } from 'vitest';
import { NO, YES, filling, missing, questionsOf } from '../lib/agent';
import type { FormField } from '../lib/fields';

let next = 0;
const field = (label: string, more: Partial<FormField> = {}): FormField => ({
  id: next++, kind: 'question', control: 'text', label, required: false, options: [], max: null, filled: false, ...more,
});
const answer = (question: string, text: string | null, more = {}) => ({ question, answer: text, options: [], private: false, ...more });
const identity = { first_name: 'Camille', last_name: 'Exemple', phone: null, city: 'Lyon', headline: null, links: [] };
const known = { identity, answers: [], local: {}, skipped: [] };

describe('ce que l’agent demande', () => {
  it('ne confie au serveur que les questions sans réponse', () => {
    const many = Array.from({ length: 200 }, (_, i) => `Pays ${i}`);
    const fields = [
      field('Prénom', { kind: 'first_name' }), field('Préavis'), field('Préavis'), field('Déjà répondu', { filled: true }),
      field('Pays', { control: 'choice', options: many }), field('J’accepte', { kind: 'agree', control: 'box' }),
    ];
    expect(questionsOf(fields)).toEqual([{ label: 'Préavis', options: [] }, { label: 'Pays', options: [] }]);
  });

  it('demande ce qui manque au profil et à la candidature, une fois chacun', () => {
    const fields = [field('Ville', { kind: 'city' }), field('Téléphone', { kind: 'phone' }), field('ERP'), field('ERP'), field('Management')];
    const asks = missing(fields, { ...known, answers: [answer('ERP', null), answer('Management', 'Équipe')] });
    expect(asks.map((a) => [a.label, a.identity])).toEqual([['Téléphone', 'phone'], ['ERP', null]]);
  });

  it('redemande une réponse qui n’entre pas dans la case', () => {
    const fields = [field('Préavis en mois', { control: 'number' })];
    const [ask] = missing(fields, { ...known, answers: [answer('Préavis en mois', 'Deux ou trois mois')] });
    expect(ask?.refused).toBe('Deux ou trois mois');
  });

  it('se contente d’une réponse gardée dans le panneau pour une question privée', () => {
    const fields = [field('RQTH')];
    const answers = [answer('RQTH', null, { private: true })];
    expect(missing(fields, { ...known, answers })[0]?.private).toBe(true);
    expect(missing(fields, { ...known, answers, local: { RQTH: 'Non' } })).toEqual([]);
    expect(missing(fields, { ...known, answers, skipped: ['RQTH'] })).toEqual([]);
  });
});

it('remplit ce qu’il sait et liste le reste, sans toucher aux cases déjà remplies', () => {
  const fields = [
    field('Nom', { kind: 'last_name' }), field('E-mail', { kind: 'email', filled: true }), field('CV', { kind: 'cv', control: 'file' }),
    field('Lettre', { kind: 'letter', control: 'long', max: 10 }), field('RQTH'), field('J’accepte', { kind: 'agree', control: 'box' }),
    field('ERP', { required: true }), field('Hobby'),
  ];
  const data = { identity, email: 'c@exemple.fr', letter: 'Madame, Monsieur, bonjour', answers: [] };
  const { items, todo } = filling(fields, data, { RQTH: 'Non' }, { cv: { base64: 'AA==', name: 'CV.pdf' }, letter: null });
  expect(items.map((i) => i.value ?? i.file?.name)).toEqual(['Exemple', 'CV.pdf', 'Non']);
  expect(todo.map((t) => [t.label, t.text])).toEqual([
    ['Lettre', 'Madame, Monsieur, bonjour'], ['J’accepte', null], ['ERP', null],
  ]);
});

it('ne coche une case que sur un oui explicite', () => {
  const box = field('J’accepte les conditions', { kind: 'agree', control: 'box', required: true });
  const many = field('Logiciels', { control: 'many', options: ['SAP', 'Sage'] });
  expect(missing([box, many], known).map((a) => [a.label, a.local])).toEqual([['J’accepte les conditions', true], ['Logiciels', true]]);
  const data = { identity, email: '', letter: '', answers: [] };
  const files = { cv: null, letter: null };
  expect(filling([box], data, { [box.label]: YES }, files).items).toHaveLength(1);
  for (const local of [{ [box.label]: NO }, {}] as Record<string, string>[]) {
    expect(filling([box], data, local, files).items).toEqual([]);
  }
});
