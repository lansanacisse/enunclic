import { type Consent, type Criteria, type Profile, setConsent } from '../lib/client';
import { DAILY_SELECTION } from '../lib/features';
import { CriteriaForm, CvUpload, Facts, IdentityForm } from './Profile';
import { ErrorNote, useAction } from './kit';

export type Step = 'identity' | 'consent' | 'criteria' | 'cv' | 'review';

/** Première étape à terminer, ou `null` si tout est prêt. */
export function nextStep(profile: Profile, criteria: Criteria, consents: Consent[]): Step | null {
  // L'identité et l'employeur d'abord : ils servent à masquer le CV avant l'envoi à l'IA.
  if (!profile.identity.first_name || !profile.identity.last_name) return 'identity';
  if (!consents.some((c) => c.purpose === 'ai_processing' && c.active)) return 'consent';
  if (DAILY_SELECTION && !criteria.job_titles.length) return 'criteria';
  if (!profile.facts.length) return 'cv';
  if (!profile.facts.some((fact) => fact.confirmed_at)) return 'review';
  return null;
}

const STEPS: Step[] = ['identity', 'consent', ...(DAILY_SELECTION ? ['criteria' as const] : []), 'cv', 'review'];
const TITLES: Record<Step, string> = {
  identity: 'Qui êtes-vous ?',
  consent: 'Votre accord pour l’IA',
  criteria: 'Que cherchez-vous ?',
  cv: 'Votre parcours',
  review: 'Relisez votre parcours',
};

export function Onboarding(props: {
  step: Step;
  profile: Profile;
  criteria: Criteria;
  consents: Consent[];
  onDone: () => Promise<unknown>;
}) {
  const { step, profile, criteria, consents, onDone } = props;
  const position = STEPS.indexOf(step) + 1;
  return (
    <main>
      <p class="progress">
        Étape {position} sur {STEPS.length}
        <progress max={STEPS.length} value={position} aria-hidden="true" />
      </p>
      <h1>{TITLES[step]}</h1>
      {step === 'identity' && (
        <IdentityForm identity={profile.identity} criteria={criteria} onSaved={onDone} submit="Continuer" />
      )}
      {step === 'consent' && <AiConsent consents={consents} onDone={onDone} />}
      {step === 'criteria' && <CriteriaForm criteria={criteria} onSaved={onDone} submit="Continuer" />}
      {step === 'cv' && (
        <>
          <p>Enunclic lit votre CV et en tire une liste d’éléments, que vous relirez juste après.</p>
          <CvUpload onRead={onDone} />
        </>
      )}
      {step === 'review' && <Facts profile={profile} onChanged={onDone} />}
    </main>
  );
}

function AiConsent({ consents, onDone }: { consents: Consent[]; onDone: () => Promise<unknown> }) {
  const { busy, problem, run } = useAction();
  const consent = consents.find((c) => c.purpose === 'ai_processing');
  return (
    <>
      <p>
        Pour lire votre CV, rédiger vos lettres et répondre aux questions des formulaires, Enunclic transmet des données à un modèle de
        langage traité en Europe.
      </p>
      <dl class="terms">
        <dt>Transmis</dt>
        <dd>Le texte de votre CV, votre parcours, l’offre choisie et les questions du formulaire.</dd>
        <dt>Masqué avant l’envoi</dt>
        <dd>Votre nom, votre employeur actuel, votre e-mail, votre téléphone et vos liens.</dd>
        <dt>Jamais transmis</dt>
        <dd>Les questions sur la santé, l’âge, la nationalité ou la famille. Elles vous sont posées, et leurs réponses ne sont pas conservées.</dd>
        <dt>Jamais automatique</dt>
        <dd>Aucune candidature n’est envoyée sans que vous l’ayez relue et envoyée vous-même.</dd>
      </dl>
      <p>Vous pouvez retirer cet accord à tout moment dans les réglages. Si vous avez ChatGPT Plus ou Pro, vous pourrez aussi y connecter votre compte.</p>
      <ErrorNote problem={problem} />
      <button type="button" class="primary" disabled={busy || !consent}
        onClick={() => run(async () => { if (consent) await setConsent(consent, true); await onDone(); })}>
        J’accepte
      </button>
    </>
  );
}
