/**
 * Session de l'utilisateur. C'est la seule chose que l'extension conserve.
 *
 * Le jeton d'accès reste en mémoire du navigateur. Le jeton de rafraîchissement est sur disque, pour
 * ne pas redemander le mot de passe chaque matin.
 */
export interface Store {
  get(key: string): Promise<unknown>;
  set(key: string, value: unknown): Promise<void>;
  remove(key: string): Promise<void>;
}

export interface Tokens {
  access_token: string;
  expires_in: number;
  refresh_token: string;
}

export class SignedOut extends Error {}

const ACCESS = 'access';
const REFRESH = 'refresh';
/** Marge pour qu'un jeton n'expire pas pendant l'appel. */
const MARGIN_MS = 30_000;

export class Session {
  #renewing: Promise<string> | null = null;

  constructor(
    private memory: Store,
    private disk: Store,
    private api: string,
    private now: () => number = Date.now,
  ) {}

  async isOpen(): Promise<boolean> {
    return typeof (await this.disk.get(REFRESH)) === 'string';
  }

  async open(tokens: Tokens): Promise<void> {
    // Le jeton de rafraîchissement d'abord : c'est le seul qu'on ne peut pas redemander.
    await this.disk.set(REFRESH, tokens.refresh_token);
    await this.memory.set(ACCESS, {
      token: tokens.access_token,
      until: this.now() + tokens.expires_in * 1000 - MARGIN_MS,
    });
  }

  async close(): Promise<void> {
    await this.memory.remove(ACCESS);
    await this.disk.remove(REFRESH);
  }

  async refreshToken(): Promise<string | null> {
    const token = await this.disk.get(REFRESH);
    return typeof token === 'string' ? token : null;
  }

  /** Jeton d'accès valide, renouvelé si besoin. `force` ignore celui en mémoire. */
  async accessToken(force = false): Promise<string> {
    if (!force) {
      const saved = (await this.memory.get(ACCESS)) as { token: string; until: number } | undefined;
      if (saved && saved.until > this.now()) return saved.token;
    }
    // Deux appels simultanés ne doivent pas utiliser deux fois le même jeton.
    this.#renewing ??= this.#renew().finally(() => {
      this.#renewing = null;
    });
    return this.#renewing;
  }

  async #renew(): Promise<string> {
    const refresh_token = await this.refreshToken();
    if (!refresh_token) throw new SignedOut();
    const response = await fetch(`${this.api}/v1/auth/refresh`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ refresh_token }),
      signal: AbortSignal.timeout(30_000),
    });
    if (response.status === 401) {
      await this.close();
      throw new SignedOut();
    }
    if (!response.ok) throw new Error(`rafraîchissement refusé (${response.status})`);
    const tokens = (await response.json()) as Tokens;
    await this.open(tokens);
    return tokens.access_token;
  }
}
