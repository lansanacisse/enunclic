import { toBase64 } from './base64';
import {
  type Commune,
  OFFLINE,
  type Problem,
  PUBLIC_PATHS,
  type Reply,
  type Request,
  SIGNED_OUT,
} from './protocol';
import { type Session, SignedOut, type Tokens } from './session';

/** Traite les demandes des pages. Les jetons ne sortent jamais d'ici. */
export class Server {
  constructor(
    private session: Session,
    private api: string,
    private geo: string,
  ) {}

  async handle(request: Request): Promise<Reply> {
    try {
      return await this.#route(request);
    } catch (error) {
      if (error instanceof SignedOut) return { ok: false, problem: SIGNED_OUT };
      return { ok: false, problem: OFFLINE };
    }
  }

  async #route(request: Request): Promise<Reply> {
    switch (request.type) {
      case 'state':
        return { ok: true, data: { signedIn: await this.session.isOpen() } };
      case 'login': {
        const { email, password } = request;
        const reply = await this.#send('POST', '/auth/login', json({ email, password }));
        if (reply.ok) await this.session.open(reply.data as Tokens);
        return reply.ok ? { ok: true, data: null } : reply;
      }
      case 'logout': {
        const refresh_token = await this.session.refreshToken();
        // La session locale est fermée même si le serveur ne répond pas.
        await this.session.close();
        if (refresh_token) {
          await this.#send('POST', '/auth/logout', json({ refresh_token })).catch(() => undefined);
        }
        return { ok: true, data: null };
      }
      case 'public':
        if (!PUBLIC_PATHS.includes(request.path)) return refused();
        return this.#send('POST', request.path, json(request.body));
      case 'api': {
        if (!/^\/[\w/-]+$/.test(request.path) || request.path.startsWith('/auth/')) return refused();
        const body = request.body === undefined ? {} : json(request.body);
        const reply = await this.#authorized(request.method, request.path, body);
        if (reply.ok && request.method === 'DELETE' && request.path === '/account') {
          await this.session.close();
        }
        return reply;
      }
      case 'upload-cv': {
        const body = Uint8Array.from(atob(request.base64), (c) => c.charCodeAt(0));
        const init = { body, headers: { 'content-type': 'application/pdf' } };
        return this.#authorized('POST', '/profile/cv', init);
      }
      case 'cv-file':
        return this.#authorized('GET', '/profile/cv/current/file', {});
      case 'communes':
        try {
          return { ok: true, data: await this.#communes(request.query) };
        } catch {
          return { ok: false, problem: NO_COMMUNES };
        }
    }
  }

  async #authorized(method: string, path: string, init: RequestInit): Promise<Reply> {
    const attempt = async (force: boolean) => {
      const token = await this.session.accessToken(force);
      const headers = { ...init.headers, authorization: `Bearer ${token}` };
      return this.#send(method, path, { ...init, headers });
    };
    const reply = await attempt(false);
    if (reply.ok || reply.problem.status !== 401) return reply;
    // Le jeton a pu être refusé avant l'heure prévue, par exemple si l'horloge est décalée.
    return attempt(true);
  }

  async #send(method: string, path: string, init: RequestInit): Promise<Reply> {
    const response = await fetch(`${this.api}/v1${path}`, {
      ...init,
      method,
      cache: 'no-store',
      credentials: 'omit',
      signal: AbortSignal.timeout(30_000),
    });
    if (response.ok && response.headers.get('content-type') === 'application/pdf') {
      return { ok: true, data: toBase64(new Uint8Array(await response.arrayBuffer())) };
    }
    const text = await response.text();
    const data: unknown = text ? parse(text) : null;
    if (response.ok) return { ok: true, data };
    const problem = data as Partial<Problem> | null;
    return {
      ok: false,
      problem: {
        code: problem?.code ?? 'unexpected',
        title: problem?.title ?? 'Le serveur a répondu de façon inattendue. Réessayez dans un instant.',
        status: response.status,
        errors: problem?.errors ?? [],
      },
    };
  }

  /** Recherche publique de communes. Seul le texte saisi est transmis. */
  async #communes(query: string): Promise<Commune[]> {
    const url = new URL('/communes', this.geo);
    url.search = new URLSearchParams({
      nom: query.slice(0, 80),
      fields: 'nom,code,codeDepartement,centre',
      boost: 'population',
      limit: '6',
    }).toString();
    const response = await fetch(url, {
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
      signal: AbortSignal.timeout(8_000),
    });
    if (!response.ok) throw new Error('recherche de communes indisponible');
    return parseCommunes(await response.json());
  }
}

export function parseCommunes(raw: unknown): Commune[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((item) => {
    const [lon, lat] = item?.centre?.coordinates ?? [];
    if (typeof item?.code !== 'string' || typeof item?.nom !== 'string') return [];
    if (typeof lat !== 'number' || typeof lon !== 'number') return [];
    const department = typeof item.codeDepartement === 'string' ? item.codeDepartement : '';
    return [{ insee_code: item.code, label: item.nom, department, lat, lon }];
  });
}

const NO_COMMUNES: Problem = {
  code: 'communes_unavailable',
  title: 'La recherche de communes ne répond pas. Vous pourrez ajouter un lieu plus tard, dans votre profil.',
  status: 0,
};

const json = (body: unknown): RequestInit => ({
  body: JSON.stringify(body),
  headers: { 'content-type': 'application/json' },
});

function parse(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

const refused = (): Reply => ({
  ok: false,
  problem: { code: 'refused', title: 'Demande refusée par l’extension.', status: 0 },
});
