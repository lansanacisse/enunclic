import { expect, test } from 'vitest';
import { highlight, month, salary } from '../lib/text';

const finding = (sentence: string) => ({ kind: 'number', excerpt: '25', sentence });

test('highlighting never loses or repeats text', () => {
  const letter = 'Bonjour.\n\nJ’ai 25 ans d’expérience. Je maîtrise SAP.\n\nÀ bientôt.';
  const segments = highlight(letter, [finding('Je maîtrise SAP.'), finding('J’ai 25 ans d’expérience.'), finding('J’ai 25 ans d’expérience.')]);
  expect(segments.map((s) => s.text).join('')).toBe(letter);
  expect(segments.filter((s) => s.finding).map((s) => s.text)).toEqual(['J’ai 25 ans d’expérience.', 'Je maîtrise SAP.']);
  expect(highlight('Rien.', [finding(''), finding('absente')])).toEqual([{ text: 'Rien.', finding: null }]);
});

test('dates and salaries read naturally', () => {
  expect(month('2019-03')).toBe('mars 2019');
  expect(month('2015')).toBe('2015');
  expect(salary(58000, 66000)).toBe('58 à 66 k€');
  expect(salary(45000, null)).toBe('dès 45 k€');
  expect(salary(null, null)).toBeNull();
});
