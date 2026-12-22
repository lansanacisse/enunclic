import { expect, it } from 'vitest';
import { letterPdf, wrap } from '../lib/pdf';

const measure = (text: string) => text.length * 6;

it('coupe entre les mots et garde les lignes vides', () => {
  expect(wrap('un deux trois\n\nquatre', 48, measure)).toEqual(['un deux', 'trois', '', 'quatre']);
});

it('donne un PDF dont la table des positions est juste', () => {
  const pdf = atob(letterPdf(`Madame, Monsieur,\n\n${'J’ai géré (seul) un budget de 5 M€ \\ an. '.repeat(120)}`, measure));
  const start = Number(/startxref\n(\d+)/.exec(pdf)?.[1]);
  expect(pdf.slice(start, start + 4)).toBe('xref');
  [...pdf.matchAll(/^(\d{10}) 00000 n/gm)].forEach(([, at], i) => {
    expect(pdf.slice(Number(at)).startsWith(`${i + 1} 0 obj`)).toBe(true);
  });
  expect(pdf).toContain('/Count 2');
  expect(pdf).toContain('J\\222ai g\\351r\\351 \\050seul\\051');
});
