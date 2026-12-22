import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { Server, parseCommunes } from '../lib/server';
import { Session, type Store } from '../lib/session';

const memory = (): Store & { data: Map<string, unknown> } => {
  const data = new Map<string, unknown>();
  return {
    data,
    get: async (key) => data.get(key),
    set: async (key, value) => void data.set(key, value),
    remove: async (key) => void data.delete(key),
  };
};

const reply = (status: number, body: unknown = null) =>
  new Response(body === null ? null : JSON.stringify(body), { status });
const tokens = (n: number) => ({ access_token: `access-${n}`, refresh_token: `refresh-${n}`, expires_in: 600 });

let now = 0;
let calls: { url: string; init: RequestInit }[] = [];
let answer: (url: string, init: RequestInit) => Response | Promise<Response>;
let disk: ReturnType<typeof memory>;
let ram: ReturnType<typeof memory>;
let session: Session;
let server: Server;

beforeEach(() => {
  now = 1_000_000;
  calls = [];
  disk = memory();
  ram = memory();
  session = new Session(ram, disk, 'http://api.test', () => now);
  server = new Server(session, 'http://api.test', 'https://geo.test');
  vi.stubGlobal('fetch', async (url: string | URL, init: RequestInit = {}) => {
    calls.push({ url: String(url), init });
    return answer(String(url), init);
  });
});
afterEach(() => vi.unstubAllGlobals());

const header = (i: number) => new Headers(calls[i]?.init.headers).get('authorization');

test('simultaneous calls renew the session only once', async () => {
  await session.open(tokens(1));
  now += 700_000;
  answer = () => reply(200, tokens(2));
  const all = await Promise.all([session.accessToken(), session.accessToken(), session.accessToken()]);
  expect(all).toEqual(['access-2', 'access-2', 'access-2']);
  expect(calls).toHaveLength(1);
  expect(disk.data.get('refresh')).toBe('refresh-2');
});

test('a refused renewal signs out, a network failure does not', async () => {
  await session.open(tokens(1));
  now += 700_000;
  answer = () => Promise.reject(new TypeError('network'));
  expect(await server.handle({ type: 'api', method: 'GET', path: '/profile' })).toMatchObject({ problem: { code: 'offline' } });
  expect(await session.isOpen()).toBe(true);
  answer = () => reply(401, { code: 'invalid_session' });
  expect(await server.handle({ type: 'api', method: 'GET', path: '/profile' })).toMatchObject({ problem: { code: 'invalid_session' } });
  expect(await session.isOpen()).toBe(false);
});

test('an access token refused early is renewed and the call repeated', async () => {
  await session.open(tokens(1));
  answer = (url, init) => {
    if (url.endsWith('/auth/refresh')) return reply(200, tokens(2));
    return new Headers(init.headers).get('authorization') === 'Bearer access-2' ? reply(200, { ok: 1 }) : reply(401, {});
  };
  expect(await server.handle({ type: 'api', method: 'GET', path: '/profile' })).toEqual({ ok: true, data: { ok: 1 } });
  expect([header(0), header(2)]).toEqual(['Bearer access-1', 'Bearer access-2']);
});

test('tokens never reach the pages', async () => {
  answer = () => reply(200, tokens(1));
  expect(await server.handle({ type: 'login', email: 'a@b.fr', password: 'x' })).toEqual({ ok: true, data: null });
  expect(await server.handle({ type: 'api', method: 'POST', path: '/auth/refresh' })).toMatchObject({ problem: { code: 'refused' } });
  for (const path of ['//evil.test', '/../x', '/profile?x=1']) {
    expect(await server.handle({ type: 'api', method: 'GET', path })).toMatchObject({ ok: false });
  }
  expect(calls).toHaveLength(1);
});

test('only the session is kept on disk', async () => {
  answer = () => reply(200, tokens(1));
  await server.handle({ type: 'login', email: 'a@b.fr', password: 'x' });
  answer = () => reply(200, { identity: { first_name: 'Camille' } });
  await server.handle({ type: 'api', method: 'GET', path: '/profile' });
  expect([...disk.data.keys()]).toEqual(['refresh']);
  answer = () => Promise.reject(new TypeError('network'));
  await server.handle({ type: 'logout' });
  expect(disk.data.size + ram.data.size).toBe(0);
});

test('incomplete communes are ignored', () => {
  const lyon = { nom: 'Lyon', code: '69123', codeDepartement: '69', centre: { type: 'Point', coordinates: [4.83, 45.76] } };
  expect(parseCommunes([lyon, { nom: 'X', code: '1' }, null])).toEqual([
    { insee_code: '69123', label: 'Lyon', department: '69', lat: 45.76, lon: 4.83 },
  ]);
  expect(parseCommunes({ message: 'erreur' })).toEqual([]);
});
