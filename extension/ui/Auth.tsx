import { useState } from 'preact/hooks';
import { login, publicPost } from '../lib/client';
import { ErrorNote, Field, Note, Submit, onSubmit, useAction } from './kit';

type Mode = 'login' | 'register' | 'verify' | 'forgot' | 'reset';

const TITLES: Record<Mode, string> = {
  login: 'Se connecter',
  register: 'Créer un compte',
  verify: 'Confirmer votre adresse',
  forgot: 'Mot de passe oublié',
  reset: 'Choisir un nouveau mot de passe',
};

export function Auth({ expired, onSignedIn }: { expired: boolean; onSignedIn: () => void }) {
  const [mode, setMode] = useState<Mode>('login');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  const { busy, problem, run, setProblem } = useAction();

  const go = (next: Mode) => {
    setProblem(null);
    setCode('');
    setMode(next);
  };
  const enter = async () => {
    await login(email, password);
    onSignedIn();
  };
  const submit = () =>
    run(async () => {
      switch (mode) {
        case 'login':
          return enter();
        case 'register':
          await publicPost('/auth/register', { email, password });
          return go('verify');
        case 'verify':
          await publicPost('/auth/verify-email', { email, password, code });
          return enter();
        case 'forgot':
          await publicPost('/auth/password/forgot', { email });
          setPassword('');
          return go('reset');
        case 'reset':
          await publicPost('/auth/password/reset', { email, code, new_password: password });
          return enter();
      }
    });
  const withCode = mode === 'verify' || mode === 'reset';
  const newPassword = mode === 'register' || mode === 'reset';

  return (
    <main class="auth">
      <p class="brand">Enunclic</p>
      {mode === 'login' && !expired && (
        <p class="lead">Chaque matin, cinq offres au plus, vraiment compatibles. Vous relisez, vous envoyez.</p>
      )}
      <h1>{TITLES[mode]}</h1>
      {expired && mode === 'login' && <Note>Votre session a expiré. Reconnectez-vous pour continuer.</Note>}
      {mode === 'verify' && (
        <Note>
          Un code a été envoyé à {email}. Si vous aviez déjà un compte, le message vous invite à vous connecter.
        </Note>
      )}
      {mode === 'reset' && <Note>Si {email} a un compte, un code vient d’être envoyé.</Note>}
      <form onSubmit={onSubmit(submit)}>
        {!withCode && (
          <Field label="Adresse e-mail" type="email" autocomplete="email" required value={email} onValue={setEmail}
            hint={mode === 'register' ? 'Préférez une adresse personnelle à celle de votre employeur.' : undefined} />
        )}
        {withCode && (
          <Field label="Code reçu par e-mail" autocomplete="one-time-code" required value={code} onValue={setCode} />
        )}
        {mode !== 'forgot' && mode !== 'verify' && (
          <Field
            label={newPassword ? 'Nouveau mot de passe' : 'Mot de passe'}
            type="password"
            autocomplete={newPassword ? 'new-password' : 'current-password'}
            required
            value={password}
            onValue={setPassword}
            hint={newPassword ? 'Au moins 12 caractères. Quelques mots au hasard conviennent très bien.' : undefined}
          />
        )}
        <ErrorNote problem={problem} />
        <Submit busy={busy}>
          {mode === 'forgot' ? 'Recevoir un code' : mode === 'verify' ? 'Confirmer' : TITLES[mode]}
        </Submit>
      </form>
      <nav class="alternatives">
        {mode !== 'login' && <button type="button" class="link" onClick={() => go('login')}>J’ai déjà un compte</button>}
        {mode === 'login' && <button type="button" class="link" onClick={() => go('register')}>Créer un compte</button>}
        {mode === 'login' && <button type="button" class="link" onClick={() => go('forgot')}>Mot de passe oublié</button>}
        {mode === 'verify' && <button type="button" class="link" onClick={() => go('register')}>Recevoir un autre code</button>}
      </nav>
    </main>
  );
}
