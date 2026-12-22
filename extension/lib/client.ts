import type { Commune, Method, Problem, PublicPath, Reply, Request } from './protocol';
import type { components } from './schema';
import { toBase64 } from './base64';

type Schemas = components['schemas'];
export type Profile = Schemas['ProfileView'];
export type Identity = Schemas['Identity'];
export type Fact = Schemas['FactView'];
export type FactContent = Schemas['FactContent'];
export type Criteria = Schemas['Criteria'];
export type Ai = Schemas['AiView'];
export type Consent = Schemas['ConsentView'];
export type Today = Schemas['TodaySelection'];
export type SelectionItem = Schemas['SelectionItem'];
export type Application = Schemas['ApplicationDetail'];
export type ApplicationSummary = Schemas['ApplicationSummary'];
export type Version = Schemas['Version'];
export type CvImport = Schemas['ImportView'];
export type Answer = Schemas['Answer'];
export type Question = Schemas['Question'];
export type FillData = Schemas['FillView'];
export type SavedAnswer = Schemas['SavedAnswer'];
export type CapturedOffer = Schemas['CapturedOffer'];
export type Alias = Schemas['InboundAlias'];
export type ExportState = Schemas['ExportView'];

/** Erreur présentable à l'utilisateur. */
export class ApiError extends Error {
  constructor(readonly problem: Problem) {
    super(problem.title);
  }
}

async function ask<T>(request: Request): Promise<T> {
  const reply = (await browser.runtime.sendMessage(request)) as Reply;
  if (!reply.ok) throw new ApiError(reply.problem);
  return reply.data as T;
}

const api = <T>(method: Method, path: string, body?: unknown) =>
  ask<T>({ type: 'api', method, path, body });

export const isSignedIn = () => ask<{ signedIn: boolean }>({ type: 'state' }).then((s) => s.signedIn);
export const login = (email: string, password: string) => ask<null>({ type: 'login', email, password });
export const logout = () => ask<null>({ type: 'logout' });
export const publicPost = (path: PublicPath, body: unknown) => ask<null>({ type: 'public', path, body });
export const searchCommunes = (query: string) => ask<Commune[]>({ type: 'communes', query });

export const getAi = () => api<Ai>('GET', '/ai');
export const connectChatGpt = () => api<{ url: string }>('POST', '/ai/chatgpt/connect');
export const chooseModel = (model: string) => api<Ai>('PUT', '/ai/chatgpt', { model });
export const disconnectChatGpt = () => api<{ confirmed: boolean }>('DELETE', '/ai/chatgpt');
export const getConsents = () => api<Consent[]>('GET', '/consents');
export const setConsent = (consent: Consent, granted: boolean) =>
  api<Consent[]>('PUT', '/consents', {
    purpose: consent.purpose,
    granted,
    text_version: consent.current_text_version,
  });

export const getProfile = () => api<Profile>('GET', '/profile');
export const setIdentity = (identity: Partial<Identity>) => api<Profile>('PATCH', '/profile', identity);
export const addFact = (content: FactContent, parent_id: string | null = null) =>
  api<Fact>('POST', '/profile/facts', { content, parent_id });
export const changeFact = (id: string, content: FactContent) =>
  api<Fact>('PATCH', `/profile/facts/${id}`, { content });
export const confirmFact = (id: string) =>
  api<Fact>('PATCH', `/profile/facts/${id}`, { confirm: true });
export const removeFact = (id: string) => api<null>('DELETE', `/profile/facts/${id}`);

export const getCriteria = () =>
  api<{ criteria: Criteria }>('GET', '/criteria').then((view) => view.criteria);
export const setCriteria = (criteria: Criteria) =>
  api<{ criteria: Criteria }>('PUT', '/criteria', criteria).then((view) => view.criteria);

export const uploadCv = async (file: File) =>
  ask<{ id: string }>({ type: 'upload-cv', base64: toBase64(new Uint8Array(await file.arrayBuffer())) });
/** CV en base64, gardé le temps de le joindre. */
export const getCvFile = () => ask<string>({ type: 'cv-file' });
export const getCvImport = (id: string) => api<CvImport>('GET', `/profile/cv/${id}`);

export const getToday = () => api<Today>('GET', '/selections/today');
export const decide = (rank: number, decision: 'kept' | 'rejected') =>
  api<null>('POST', `/selections/today/items/${rank}/decision`, { decision });

export const getApplications = () => api<ApplicationSummary[]>('GET', '/applications');
export const getApplication = (id: string) => api<Application>('GET', `/applications/${id}`);
export const captureOffer = (offer: CapturedOffer) => api<{ id: string }>('POST', '/offers/capture', offer);
export const prepare = (offer_id: string, questions: Question[] = []) =>
  api<{ id: string }>('POST', '/applications', { offer_id, questions });
export const addQuestions = (id: string, questions: Question[]) =>
  api<Application>('POST', `/applications/${id}/questions`, { questions });
export const giveAnswer = (id: string, question: string, answer: string | null) =>
  api<Application>('POST', `/applications/${id}/answers`, { answers: [{ question, answer }] });
export const revise = (id: string, instruction: string) =>
  api<Application>('POST', `/applications/${id}/revise`, { instruction });
export const getFill = (id: string) => api<FillData>('GET', `/applications/${id}/fill`);
export const getSavedAnswers = () => api<SavedAnswer[]>('GET', '/profile/answers');
export const saveAnswer = (question: string, answer: string) =>
  api<null>('POST', '/profile/answers', { question, answer });
export const removeSavedAnswer = (id: string) => api<null>('DELETE', `/profile/answers/${id}`);
export const saveVersion = (id: string, letter: string, answers: (string | null)[]) =>
  api<Application>('POST', `/applications/${id}/versions`, { letter, answers });
export const approve = (id: string, version_id: string, confirm_findings: boolean) =>
  api<Application>('POST', `/applications/${id}/approve`, { version_id, confirm_findings });
export const markSent = (id: string) => api<Application>('POST', `/applications/${id}/sent`, {});
export const setStatus = (id: string, status: string) =>
  api<Application>('PATCH', `/applications/${id}`, { status });
export const setFollowUp = (id: string, due_on: string | null, note: string | null) =>
  api<Application>('PUT', `/applications/${id}/follow-up`, { due_on, note });

export const getAlias = () => api<Alias>('GET', '/inbound-alias');
export const createAlias = () => api<Alias>('POST', '/inbound-alias');
export const requestExport = () => api<{ id: string }>('POST', '/account/export');
export const getExport = (id: string) => api<ExportState>('GET', `/account/export/${id}`);
export const deleteAccount = (password: string) => api<null>('DELETE', '/account', { password });
