import { useEffect, useState } from 'preact/hooks';
import { getConsents, getCriteria, getProfile, isSignedIn } from '../lib/client';
import { DAILY_SELECTION } from '../lib/features';
import { AgentView } from './Agent';
import { ApplicationList, ApplicationView } from './Applications';
import { Auth } from './Auth';
import { Onboarding, nextStep } from './Onboarding';
import { ProfileView } from './Profile';
import { SettingsView } from './Settings';
import { TodayView } from './Today';
import { ErrorNote, Loading, onSignedOut, useLoad } from './kit';
import { onTarget } from '../lib/tab';

const HOSTS = { origins: [`${new URL(__API_URL__).protocol}//${new URL(__API_URL__).hostname}/*`] };

export function App() {
  const [state, setState] = useState<'loading' | 'out' | 'expired' | 'in'>('loading');
  const [allowed, setAllowed] = useState(true);
  useEffect(() => {
    onSignedOut.run = () => setState('expired');
    void browser.permissions.contains(HOSTS).then(setAllowed);
    isSignedIn().then((signedIn) => setState(signedIn ? 'in' : 'out'), () => setState('out'));
  }, []);
  if (!allowed) return <Permission onGranted={() => setAllowed(true)} />;
  if (state === 'loading') return <Loading />;
  if (state !== 'in') return <Auth expired={state === 'expired'} onSignedIn={() => setState('in')} />;
  return <Home onSignedOut={() => setState('out')} />;
}

/** Firefox permet de retirer cet accès à tout moment. */
function Permission({ onGranted }: { onGranted: () => void }) {
  return (
    <main class="auth">
      <p class="brand">Enunclic</p>
      <h1>Autoriser la connexion</h1>
      <p>Firefox doit vous demander l’autorisation de joindre le serveur Enunclic. Aucun autre site n’est concerné.</p>
      <button type="button" class="primary"
        onClick={() => void browser.permissions.request(HOSTS).then((ok) => ok && onGranted())}>
        Autoriser
      </button>
    </main>
  );
}

const load = async () => {
  const [profile, criteria, consents] = await Promise.all([getProfile(), getCriteria(), getConsents()]);
  return { profile, criteria, consents };
};

type Tab = 'agent' | 'today' | 'applications' | 'profile' | 'settings';
const TABS: [Tab, string][] = [
  ['agent', 'Postuler'],
  ...(DAILY_SELECTION ? [['today', 'Offres'] satisfies [Tab, string]] : []),
  ['applications', 'Candidatures'],
  ['profile', 'Profil'],
  ['settings', 'Réglages'],
];

function Home(props: { onSignedOut: () => void }) {
  const { value, problem, reload, setValue } = useLoad(load, 'home');
  const [tab, setTab] = useState<Tab>('agent');
  const [application, setApplication] = useState<string | null>(null);
  const refresh = async () => setValue(await load());
  useEffect(() => window.scrollTo(0, 0), [tab, application]);
  // Un clic sur l'icône parle toujours de la page affichée.
  useEffect(() => onTarget(() => { setApplication(null); setTab('agent'); }), []);

  if (problem) return <main><ErrorNote problem={problem} retry={reload} /></main>;
  if (!value) return <Loading />;
  const step = nextStep(value.profile, value.criteria, value.consents);
  // Pendant la mise en route, seuls les réglages restent accessibles.
  if (step && tab !== 'settings') {
    return (
      <>
        <Onboarding key={step} step={step} {...value} onDone={refresh} />
        <footer><button type="button" class="link" onClick={() => setTab('settings')}>Réglages et compte</button></footer>
      </>
    );
  }
  const open = (next: Tab) => {
    setApplication(null);
    setTab(next);
  };
  return (
    <>
      <nav class="tabs" aria-label="Principal">
        {TABS.map(([key, text]) => (
          <button key={key} type="button" aria-current={tab === key ? 'page' : undefined} onClick={() => open(key)}>{text}</button>
        ))}
      </nav>
      <main>
        {application ? (
          <ApplicationView id={application} onBack={() => setApplication(null)} />
        ) : tab === 'agent' ? (
          <AgentView profile={value.profile} consents={value.consents} onChanged={refresh} />
        ) : tab === 'today' ? (
          <TodayView onOpen={setApplication} />
        ) : tab === 'applications' ? (
          <ApplicationList onOpen={setApplication} />
        ) : tab === 'profile' ? (
          <ProfileView criteria={value.criteria} onChanged={refresh} />
        ) : (
          <SettingsView consents={value.consents} onChanged={refresh} onSignedOut={props.onSignedOut} />
        )}
      </main>
    </>
  );
}
