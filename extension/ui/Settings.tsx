import { useState } from 'preact/hooks';
import {
  type Consent,
  createAlias,
  deleteAccount,
  getAlias,
  getExport,
  logout,
  requestExport,
  setConsent,
} from '../lib/client';
import { AiChoice } from './AiChoice';
import { DAILY_SELECTION } from '../lib/features';
import { ErrorNote, Field, Note, onSubmit, useAction, useLoad } from './kit';

const PURPOSES: Record<Consent['purpose'], [string, string]> = {
  ai_processing: ['Analyse par l’IA', 'Lecture du CV, rédaction des lettres et des réponses. Votre nom et votre employeur sont masqués.'],
  openai_processing: ['Votre compte ChatGPT', 'Les mêmes données, transmises à OpenAI.'],
  email_alerts: ['Lecture de vos alertes', 'Les alertes que vous transférez à votre adresse Enunclic. Le message n’est pas conservé.'],
  offer_capture: ['Enregistrement d’une offre', 'L’offre pour laquelle vous préparez une candidature, seulement quand vous cliquez.'],
};

export function SettingsView(props: { consents: Consent[]; onChanged: () => Promise<unknown>; onSignedOut: () => void }) {
  const { busy, problem, run } = useAction();
  const alerts = props.consents.some((c) => c.purpose === 'email_alerts' && c.active);
  return (
    <>
      <h1>Réglages</h1>
      <AiChoice consents={props.consents} onChanged={props.onChanged} />
      <section>
        <h2>Vos accords</h2>
        {props.consents.filter((c) => c.purpose !== 'openai_processing' && (DAILY_SELECTION || c.purpose !== 'email_alerts')).map((consent) => (
          <label key={consent.purpose} class="switch">
            <input type="checkbox" checked={consent.active} disabled={busy}
              onChange={(event) => {
                const granted = event.currentTarget.checked;
                void run(async () => { await setConsent(consent, granted); await props.onChanged(); });
              }} />
            <span>
              <strong>{PURPOSES[consent.purpose][0]}</strong>
              {PURPOSES[consent.purpose][1]}
            </span>
          </label>
        ))}
        <ErrorNote problem={problem} />
      </section>
      {alerts && <AlertAddress />}
      <ExportData />
      <section>
        <h2>Affichage</h2>
        <button type="button" onClick={() => void browser.tabs.create({ url: browser.runtime.getURL('/page.html') })}>
          Ouvrir Enunclic dans un onglet
        </button>
      </section>
      <section>
        <h2>Session</h2>
        <button type="button" disabled={busy} onClick={() => run(async () => { await logout(); props.onSignedOut(); })}>Se déconnecter</button>
      </section>
      <DeleteAccount onDeleted={props.onSignedOut} />
    </>
  );
}

function AlertAddress() {
  const { value, problem, setValue } = useLoad(getAlias, 'alias');
  const action = useAction();
  return (
    <section>
      <h2>Adresse pour vos alertes</h2>
      {value?.address ? (
        <>
          <p>Transférez vos alertes d’emploi à cette adresse, qui n’appartient qu’à vous.</p>
          <p class="address"><code>{value.address}</code></p>
          {value.forwarding_code && <Note>Code demandé par Gmail : <strong>{value.forwarding_code}</strong></Note>}
        </>
      ) : (
        <button type="button" disabled={action.busy || !value} onClick={() => action.run(async () => setValue(await createAlias()))}>
          Créer mon adresse
        </button>
      )}
      <ErrorNote problem={problem ?? action.problem} />
    </section>
  );
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function ExportData() {
  const { busy, problem, run } = useAction();
  const [failed, setFailed] = useState(false);
  const download = () =>
    run(async () => {
      setFailed(false);
      const { id } = await requestExport();
      for (let i = 0; i < 30; i++) {
        const state = await getExport(id);
        if (state.status === 'failed') break;
        if (state.status === 'done') {
          const url = URL.createObjectURL(new Blob([JSON.stringify(state.archive, null, 2)], { type: 'application/json' }));
          Object.assign(document.createElement('a'), { href: url, download: 'enunclic-mes-donnees.json' }).click();
          setTimeout(() => URL.revokeObjectURL(url), 10_000);
          return;
        }
        await wait(1000);
      }
      setFailed(true);
    });
  return (
    <section>
      <h2>Vos données</h2>
      <p>Tout ce qu’Enunclic sait de vous, dans un fichier. Il contient votre CV, gardez-le en lieu sûr.</p>
      <button type="button" disabled={busy} onClick={download}>{busy ? 'Préparation' : 'Télécharger mes données'}</button>
      {failed && <Note>L’export n’a pas abouti. Réessayez dans quelques minutes.</Note>}
      <ErrorNote problem={problem} />
    </section>
  );
}

function DeleteAccount({ onDeleted }: { onDeleted: () => void }) {
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState('');
  const { busy, problem, run } = useAction();
  return (
    <section>
      <h2>Supprimer mon compte</h2>
      <p>Votre profil, votre CV et vos candidatures sont effacés aussitôt. C’est définitif.</p>
      {open ? (
        <form class="inline" onSubmit={onSubmit(() => run(async () => { await deleteAccount(password); onDeleted(); }))}>
          <Field label="Confirmez avec votre mot de passe" type="password" autocomplete="current-password" required
            value={password} onValue={setPassword} />
          <ErrorNote problem={problem} />
          <div class="row">
            <button type="submit" class="danger" disabled={busy}>Supprimer définitivement</button>
            <button type="button" onClick={() => setOpen(false)}>Annuler</button>
          </div>
        </form>
      ) : (
        <button type="button" onClick={() => setOpen(true)}>Supprimer mon compte</button>
      )}
    </section>
  );
}
