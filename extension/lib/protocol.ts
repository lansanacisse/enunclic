/** Messages entre les pages de l'extension et l'arrière-plan, seul à parler au réseau. */

export type Request =
  | { type: 'state' }
  | { type: 'login'; email: string; password: string }
  | { type: 'logout' }
  | { type: 'public'; path: PublicPath; body: unknown }
  | { type: 'api'; method: Method; path: string; body?: unknown }
  | { type: 'upload-cv'; base64: string }
  | { type: 'cv-file' }
  | { type: 'communes'; query: string };

export type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

export const PUBLIC_PATHS = [
  '/auth/register',
  '/auth/verify-email',
  '/auth/password/forgot',
  '/auth/password/reset',
] as const;
export type PublicPath = (typeof PUBLIC_PATHS)[number];

export interface FieldError {
  field: string;
  message: string;
}

export interface Problem {
  code: string;
  title: string;
  status: number;
  errors?: FieldError[];
}

export type Reply = { ok: true; data: unknown } | { ok: false; problem: Problem };

export interface Commune {
  insee_code: string;
  label: string;
  department: string;
  lat: number;
  lon: number;
}

export const OFFLINE: Problem = {
  code: 'offline',
  title: 'Le serveur Enunclic ne répond pas. Vérifiez votre connexion, puis réessayez.',
  status: 0,
};

export const SIGNED_OUT: Problem = {
  code: 'invalid_session',
  title: 'Votre session a expiré. Reconnectez-vous.',
  status: 401,
};
