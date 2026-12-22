import { useEffect, useState } from 'preact/hooks';
import { type Consent, chooseModel, connectChatGpt, disconnectChatGpt, getAi, setConsent } from '../lib/client';
import { isSignInPage } from '../lib/sites';
import { ErrorNote, Note, useAction, useLoad } from './kit';

/** L'IA d'Enunclic, ou le compte ChatGPT de l'utilisateur. Le mot de passe se tape chez OpenAI. */
export function AiChoice({ consents, onChanged }: { consents: Consent[]; onChanged: () => Promise<unknown> }) {
  const { value: ai, setValue } = useLoad(getAi, 'ai');
  const { busy, problem, run } = useAction();
  const [waiting, setWaiting] = useState(false);
  const [unconfirmed, setUnconfirmed] = useState(false);
  const account = ai?.chatgpt;
  const connected = !!account && !account.expired;

  // La connexion se termine dans un autre onglet : on attend qu'elle apparaisse.
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(async () => {
      const next = await getAi().catch(() => null);
      if (!next?.chatgpt || next.chatgpt.expired) return;
      setValue(next);
      setWaiting(false);
    }, 2000);
    const end = setTimeout(() => setWaiting(false), 10 * 60_000);
    return () => {
      clearInterval(timer);
      clearTimeout(end);
    };
  }, [waiting]);

  if (!ai?.chatgpt_available) return null;

  const connect = () => run(async () => {
    setUnconfirmed(false);
    const consent = consents.find((c) => c.purpose === 'openai_processing');
    if (consent && !consent.active) {
      await setConsent(consent, true);
      await onChanged();
    }
    const { url } = await connectChatGpt();
    if (!isSignInPage(url)) throw new Error('adresse de connexion inattendue');
    await browser.tabs.create({ url });
    setWaiting(true);
  });
  const disconnect = () => run(async () => {
    const { confirmed } = await disconnectChatGpt();
    setUnconfirmed(!confirmed);
    const consent = consents.find((c) => c.purpose === 'openai_processing');
    if (consent) await setConsent(consent, false);
    await onChanged();
    setValue(await getAi());
  });

  return (
    <section class="ai">
      <h2>Votre IA</h2>
      {connected ? (
        <>
          <p>Vos lettres sont écrites avec votre compte ChatGPT{account.email && <>, <strong>{account.email}</strong></>}. L’usage est pris sur votre forfait.</p>
          <div class="field">
            <label for="modele">Modèle</label>
            <select id="modele" value={account.model ?? ''} disabled={busy}
              onChange={(event) => { const model = event.currentTarget.value; void run(async () => setValue(await chooseModel(model))); }}>
              {account.models.map((model) => <option key={model.id} value={model.id}>{model.name}</option>)}
            </select>
          </div>
          <button type="button" disabled={busy} onClick={disconnect}>Revenir à l’IA d’Enunclic</button>
        </>
      ) : (
        <>
          {account ? (
            <Note>Votre session ChatGPT a pris fin. Reconnectez-vous pour continuer avec votre compte.</Note>
          ) : (
            <p>Enunclic utilise sa propre IA, traitée en Europe. Si vous êtes abonné à ChatGPT Plus ou Pro, vous pouvez utiliser votre compte à la place.</p>
          )}
          <p class="hint">
            Vous vous connectez sur le site d’OpenAI, Enunclic ne voit jamais votre mot de passe. Votre parcours, l’offre et les questions du
            formulaire seront alors transmis à OpenAI, qui peut les traiter hors d’Europe. Votre nom et votre employeur restent masqués.
          </p>
          <div class="row">
            <button type="button" disabled={busy} onClick={connect}>Continuer avec ChatGPT</button>
            {account && <button type="button" disabled={busy} onClick={disconnect}>Revenir à l’IA d’Enunclic</button>}
          </div>
          {waiting && <p role="status">Connectez-vous dans l’onglet qui vient de s’ouvrir. Je vous attends ici.</p>}
        </>
      )}
      {unconfirmed && <Note>OpenAI n’a pas confirmé la déconnexion. Retirez l’accès d’Enunclic dans les réglages de ChatGPT.</Note>}
      <ErrorNote problem={problem} />
    </section>
  );
}
