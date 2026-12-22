import { describe, expect, it } from 'vitest';
import { type Clues, classify, fit } from '../lib/fields';
import { isSignInPage, siteOf } from '../lib/sites';

const clues = (label: string, more: Partial<Clues> = {}): Clues => ({
  label, name: '', autocomplete: '', type: 'text', control: 'text', ...more,
});

describe('reconnaissance des cases', () => {
  it.each([
    ['Prénom', 'first_name'], ['Nom', 'last_name'], ['Nom de famille', 'last_name'], ['First name', 'first_name'],
    ['Nom et prénom', 'full_name'], ['Adresse e-mail', 'email'], ['Téléphone portable', 'phone'], ['Ville', 'city'],
    ['Profil LinkedIn', 'linkedin'], ['Nom de votre entreprise actuelle', 'question'], ['Votre préavis', 'question'],
  ])('« %s »', (label, kind) => expect(classify(clues(label))).toBe(kind));

  it('distingue la lettre des autres textes longs', () => {
    const long = { control: 'long' } as const;
    expect(classify(clues('Votre lettre de motivation', long))).toBe('letter');
    expect(classify(clues('Message au recruteur', long))).toBe('letter');
    expect(classify(clues('Pourquoi cette entreprise ?', long))).toBe('question');
  });

  it('ne joint le CV que là où il est demandé, et met à part les cases à cocher', () => {
    expect(classify(clues('Votre CV (PDF)', { control: 'file' }))).toBe('cv');
    expect(classify(clues('Lettre de motivation', { control: 'file' }))).toBe('letter_file');
    expect(classify(clues('Diplôme', { control: 'file' }))).toBe('manual');
    expect(classify(clues('J’accepte les conditions', { control: 'box' }))).toBe('agree');
  });

  it('suit d’abord l’indication du site', () => {
    expect(classify(clues('Comment vous appelle-t-on ?', { autocomplete: 'section-a given-name' }))).toBe('first_name');
    expect(classify(clues('', { name: 'candidate[firstName]' }))).toBe('first_name');
  });
});

describe('mise au format', () => {
  const field = (control: Clues['control'], options: string[] = [], max: number | null = null) => ({ control, options, max });
  it.each([
    ['62 000 €', '62000'], ['62\u202f000', '62000'], ['62 k€', '62000'], ['3 mois', '3'], ['2,5', '2.5'], ['2 ou 3 mois', null], ['Trois', null],
  ])('nombre « %s »', (raw, expected) => expect(fit(field('number'), raw)).toBe(expected));

  it('accepte une date française et refuse une date impossible', () => {
    expect(fit(field('date'), '5/1/2027')).toBe('2027-01-05');
    expect(fit(field('date'), '2027-01-05')).toBe('2027-01-05');
    expect(fit(field('date'), '40/01/2027')).toBeNull();
    expect(fit(field('date'), 'dès que possible')).toBeNull();
  });

  it('n’accepte un choix multiple que si tout est proposé', () => {
    expect(fit(field('many', ['SAP', 'Sage']), 'SAP\nSage')).toBe('SAP\nSage');
    expect(fit(field('many', ['SAP', 'Sage']), 'SAP\nOracle')).toBeNull();
  });

  it('ne choisit que parmi les choix, et ne coupe jamais un texte trop long', () => {
    expect(fit(field('choice', ['Équipe', 'Projet']), 'equipe')).toBe('Équipe');
    expect(fit(field('choice', ['Oui', 'Non']), 'Peut-être')).toBeNull();
    expect(fit(field('long', [], 5), 'Bonjour')).toBeNull();
  });
});

it('reconnaît les sites à règles particulières et leurs sous-domaines', () => {
  expect(siteOf('https://www.apec.fr/candidat')?.access).toBe('form');
  expect(siteOf('https://fr.linkedin.com/jobs')?.access).toBe('none');
  expect(siteOf('https://recrutement.apec.fr.exemple.com/')).toBeNull();
  expect(siteOf('pas une adresse')).toBeNull();
});

it('n’ouvre que la vraie page de connexion d’OpenAI', () => {
  expect(isSignInPage('https://auth.openai.com/api/accounts/authorize?state=1')).toBe(true);
  expect(isSignInPage('https://auth.openai.com.exemple.com/')).toBe(false);
  expect(isSignInPage('http://auth.openai.com/')).toBe(false);
});
