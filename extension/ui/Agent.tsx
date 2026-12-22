import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { type Ask, type Todo, afterFill, filling, missing, questionsOf } from '../lib/agent';
import {
  type Application,
  type Consent,
  type Profile,
  type Version,
  addQuestions,
  approve,
  captureOffer,
  getApplication,
  getCvFile,
  getFill,
  giveAnswer,
  markSent,
  prepare,
  revise,
  saveAnswer,
  setConsent,
  setIdentity,
} from '../lib/client';
import { AND, type FormField, fit } from '../lib/fields';
import type { PageOffer } from '../lib/page';
import { letterPdf, measureWith } from '../lib/pdf';
import { type Page, allowFrame, fillPage, isFrameAllowed, onTarget, readPage, showSend } from '../lib/tab';
import { failure, highlight, label as statusLabel } from '../lib/text';
import { Choices, ErrorNote, Field, Submit, onSubmit, onSubmitText, useAction } from './kit';

/** Candidature en cours, gardée pour la session du navigateur : seulement son identifiant. */
const CURRENT = 'current';
const EDITABLE = ['preparing', 'to_review', 'approved', 'failed'];

interface Said {
  question: string;
  answer: string;
}

export function AgentView(props: { profile: Profile; consents: Consent[]; onChanged: () => Promise<unknown> }) {
  const { profile, consents, onChanged } = props;
  const [page, setPage] = useState<Page | null>(null);
  const [application, setApplication] = useState<Application | null>(null);
  const [said, setSaid] = useState<Said[]>([]);
  const [local, setLocal] = useState<Record<string, string>>({});
  const [skipped, setSkipped] = useState<string[]>([]);
  const [report, setReport] = useState<{ done: number; todo: Todo[] } | null>(null);
  const [stale, setStale] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const { busy, problem, run } = useAction();
  const end = useRef<HTMLDivElement>(null);

  const read = async () => {
    setReport(null);
    setStale(false);
    setPage(await readPage());
  };
  const follow = async (id: string | null) => {
    if (id) await browser.storage.session.set({ [CURRENT]: id });
    else await browser.storage.session.remove(CURRENT);
    setSaid([]);
    setLocal({});
    setSkipped([]);
    setReport(null);
    setApplication(id ? await getApplication(id) : null);
  };
  useEffect(() => {
    void read();
    void browser.storage.session.get(CURRENT).then(async (kept) => {
      const id = kept[CURRENT];
      if (typeof id !== 'string') return;
      const found = await getApplication(id).catch(() => null);
      if (found && EDITABLE.includes(found.status)) setApplication(found);
    });
    return onTarget(() => void read());
  }, []);

  // La rédaction se fait sur le serveur : on attend son résultat.
  const waiting = application?.status === 'preparing';
  useEffect(() => {
    if (!waiting || !application) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const look = async () => {
      const next = await getApplication(application.id).catch(() => null);
      if (stopped) return;
      if (next && next.status !== 'preparing') setApplication(next);
      else timer = setTimeout(look, 1500);
    };
    timer = setTimeout(look, 1000);
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [waiting, application?.id]);

  const scan = page?.state === 'read' ? page.scan : null;
  const fields = scan?.fields ?? [];
  const version = application?.versions[0];
  const ready = !!application && !!version && !waiting && EDITABLE.includes(application.status);

  // Un formulaire découvert en cours de route apporte ses propres questions.
  const asked = questionsOf(fields);
  const unknown = ready ? asked.filter((q) => !version.answers.some((a) => a.question === q.label && same(a.options ?? [], q.options ?? []))) : [];
  const newForm = unknown.map((q) => q.label).join('|');
  useEffect(() => {
    if (ready && newForm && application) {
      void run(async () => {
        try {
          setApplication(await addQuestions(application.id, unknown));
        } catch (error) {
          // Un autre panneau vient peut-être de le faire.
          const now = await getApplication(application.id);
          if (now.status !== 'preparing') throw error;
          setApplication(now);
        }
      });
    }
  }, [ready, newForm, application?.id, attempt]);

  const asks = ready && !newForm ? missing(fields, { identity: profile.identity, answers: version.answers, local, skipped }) : [];
  const [ask] = asks;
  useEffect(() => {
    end.current?.scrollIntoView({ block: 'end' });
  }, [application?.status, version?.id, ask?.label, report, said.length]);

  const reply = (text: string, remember: boolean) => {
    if (!ask || !application) return;
    void run(async () => {
      if (ask.identity) {
        await setIdentity(ask.identity === 'linkedin'
          ? { links: [...(profile.identity.links ?? []), /^https?:/.test(text) ? text.replace(/^http:/, 'https:') : `https://${text}`] }
          : { [ask.identity]: text });
        await onChanged();
      } else if (ask.private || ask.local) {
        setLocal((all) => ({ ...all, [ask.label]: text }));
      } else {
        setApplication(await giveAnswer(application.id, ask.label, text));
        // Une ancienne réponse gardée ici ne doit pas masquer la nouvelle.
        if (remember) await saveAnswer(ask.label, text);
      }
      setSaid((all) => [...all, { question: ask.label, answer: ask.private ? 'Réponse gardée ici, non enregistrée' : text.split(AND).join(', ') }]);
    });
  };
  const skip = () => {
    if (!ask) return;
    setSkipped((all) => [...all, ask.label]);
    setSaid((all) => [...all, { question: ask.label, answer: 'Je le remplirai moi-même' }]);
  };

  const fillIn = (confirmed: boolean) => run(async () => {
    if (!application || !version || page?.state !== 'read') return;
    if (application.status !== 'approved') setApplication(await approve(application.id, version.id, confirmed));
    const data = await getFill(application.id);
    const name = [data.identity.first_name, data.identity.last_name].filter(Boolean).join(' ');
    const wants = (kind: string) => fields.some((f) => f.kind === kind && !f.filled);
    const { items, todo } = filling(fields, data, local, {
      cv: data.cv_available && wants('cv') ? { base64: await getCvFile(), name: `CV ${name}.pdf` } : null,
      letter: wants('letter_file')
        ? { base64: letterPdf(data.letter, measureWith(document.createElement('canvas'))), name: `Lettre ${name}.pdf` } : null,
    });
    const result = await fillPage(page, items);
    if (result.stale) setStale(true);
    else setReport({ done: result.done.length, todo: afterFill(fields, items, todo, result) });
  });

  const start = (offer: PageOffer, url: string, pasted: boolean) => run(async () => {
    const consent = consents.find((c) => c.purpose === 'offer_capture');
    if (consent && !consent.active) {
      await setConsent(consent, true);
      await onChanged();
    }
    const { id: offerId } = await captureOffer({
      url, pasted, title: offer.title.trim(), description: offer.description.trim(),
      company: offer.company.trim() || null, location: offer.location.trim() || null,
    });
    const { id } = await prepare(offerId, asked);
    await follow(id);
  });

  if (!page) return <Says busy>Je regarde la page</Says>;
  const form = fields.length > 0;
  const finished = application && !EDITABLE.includes(application.status);
  return (
    <div class="agent">
      <h1 class="sr">Postuler</h1>
      {!application && <Start page={page} form={fields} busy={busy} needsConsent={!consents.some((c) => c.purpose === 'offer_capture' && c.active)} onStart={start} />}
      {application && (
        <>
          <Says done>
            Candidature pour <strong>{application.offer.title}</strong>{application.offer.company && `, ${application.offer.company}`}.{' '}
            {!finished && <button type="button" class="link" disabled={busy} onClick={() => run(() => follow(null))}>Changer d’offre</button>}
          </Says>
          {scan && form && <Says done>{formSentence(fields)}</Says>}
          {waiting && <Says busy>{version ? 'Je complète votre candidature' : 'Je rédige votre lettre à partir de votre parcours, moins d’une minute en général'}</Says>}
          {application.status === 'failed' && (
            <Says>
              <p>{failure(application.error_code)}</p>
              {application.offer_id && <button type="button" disabled={busy} onClick={() => run(async () => { await prepare(application.offer_id ?? '', asked); setApplication(await getApplication(application.id)); })}>Réessayer</button>}
            </Says>
          )}
          {ready && application.error_code && <Says>{failure(application.error_code)} Votre lettre précédente est gardée.</Says>}
          {ready && <LetterCard key={version.id} version={version} open={!ask && !report} />}
          {said.map((item) => (
            <div key={item.question}>
              <Says>{item.question}</Says>
              <p class="you">{item.answer}</p>
            </div>
          ))}
          {ask && <Question key={ask.label} ask={ask} busy={busy} left={asks.length} onReply={reply} onSkip={skip} />}
          {ready && !newForm && !ask && !report && (
            <Confirm key={version.id} {...{ version, fields, local, page, busy, stale }} approved={application.status === 'approved'}
              onRead={() => void read()} onFill={fillIn} onApprove={(confirmed) => run(async () => setApplication(await approve(application.id, version.id, confirmed)))}
              onAnswer={(question, answer) => run(async () => setApplication(await giveAnswer(application.id, question, answer)))} />
          )}
          {report && <Report {...report} onShow={page.state === 'read' ? () => showSend(page) : undefined} />}
          {ready && !ask && (report || (application.status === 'approved' && !form)) && (
            <div class="row">
              <button type="button" class="primary" disabled={busy} onClick={() => run(async () => setApplication(await markSent(application.id)))}>Je l’ai envoyée</button>
              {report && <button type="button" disabled={busy} onClick={() => void read()}>Relire la page</button>}
            </div>
          )}
          {finished && (
            <Says done>
              <p>Candidature notée comme « {statusLabel(application.status)} ». Vous la suivrez dans l’onglet Candidatures.</p>
              <button type="button" disabled={busy} onClick={() => run(() => follow(null))}>Nouvelle offre</button>
            </Says>
          )}
        </>
      )}
      <ErrorNote problem={problem} retry={newForm && ready ? () => setAttempt((n) => n + 1) : undefined} />
      {ready && !ask && !newForm && <Composer busy={busy} onSend={(text) => {
        setReport(null);
        void run(async () => setApplication(await revise(application.id, text)));
      }} />}
      <div ref={end} />
    </div>
  );
}

const same = (a: string[], b: string[]) => a.length === b.length && a.every((item, i) => item === b[i]);

function formSentence(fields: FormField[]): string {
  const done = fields.filter((f) => f.filled).length;
  const cases = fields.length > 1 ? `${fields.length} cases` : 'une case';
  return `Formulaire trouvé, ${cases}${done ? `, dont ${done} déjà ${done > 1 ? 'remplies, que je ne changerai pas' : 'remplie, que je ne changerai pas'}` : ''}.`;
}

/** Une prise de parole de l'agent. */
function Says(props: { children: ComponentChildren; busy?: boolean; done?: boolean }) {
  return (
    <div class={`says${props.busy ? ' busy' : ''}${props.done ? ' done' : ''}`} role={props.busy ? 'status' : undefined}>
      {props.children}
    </div>
  );
}

function Start(props: {
  page: Page;
  form: FormField[];
  busy: boolean;
  needsConsent: boolean;
  onStart: (offer: PageOffer, url: string, pasted: boolean) => void;
}) {
  const { page, form, busy } = props;
  const [paste, setPaste] = useState(false);
  const offer = page.state === 'read' ? page.scan.offer : null;
  const url = page.state === 'read' ? page.scan.url : page.state === 'closed' ? page.url : '';
  const consent = props.needsConsent && (
    <p class="hint">En continuant, vous acceptez qu’Enunclic enregistre cette offre dans votre compte. Vous pouvez retirer cet accord dans les réglages.</p>
  );
  if (offer && !paste) {
    return (
      <>
        <Says done>J’ai lu cette page.</Says>
        {form.length > 0 && <Says done>{formSentence(form)}</Says>}
        <OfferForm key={url} offer={offer} busy={busy} onSave={(next) => props.onStart(next, url, false)}>{consent}</OfferForm>
        <button type="button" class="link" onClick={() => setPaste(true)}>Ce n’est pas la bonne annonce, la coller</button>
      </>
    );
  }
  return (
    <>
      <Says>
        {page.state === 'closed' ? (
          <>
            <p>{page.site} interdit les extensions qui agissent sur ses pages, et pourrait suspendre votre compte.</p>
            <p>Copiez l’annonce et collez-la ci-dessous. Je prépare la lettre, vous la recopiez. Si « Postuler » vous mène au site de l’entreprise, cliquez là-bas sur mon icône et je remplirai le formulaire.</p>
          </>
        ) : page.state === 'read' && page.site ? (
          <p>{page.site} n’autorise pas la copie de ses annonces. Collez celle-ci ci-dessous, je m’occupe du formulaire.</p>
        ) : page.state === 'read' ? (
          <p>Je n’ai pas reconnu d’annonce sur cette page. Vous pouvez la coller ici.</p>
        ) : (
          <>
            <p><strong>Ouvrez une offre qui vous intéresse, puis cliquez sur mon icône dans la barre du navigateur.</strong></p>
            <p>Je ne vois une page que lorsque vous cliquez. Vous pouvez aussi coller une annonce.</p>
          </>
        )}
      </Says>
      {form.length > 0 && <Says done>{formSentence(form)}</Says>}
      {paste || page.state !== 'none' ? (
        <OfferForm key={`coller ${url}`} pasted url={url} busy={busy} offer={{ title: '', company: '', location: '', description: '' }}
          onSave={(next, link) => props.onStart(next, link, true)}>{consent}</OfferForm>
      ) : (
        <button type="button" onClick={() => setPaste(true)}>Coller une annonce</button>
      )}
    </>
  );
}

function OfferForm(props: {
  offer: PageOffer;
  pasted?: boolean;
  url?: string;
  busy: boolean;
  onSave: (offer: PageOffer, url: string) => void;
  children: ComponentChildren;
}) {
  const [offer, setOffer] = useState(props.offer);
  const [url, setUrl] = useState(props.url ?? '');
  const change = (part: Partial<PageOffer>) => setOffer((now) => ({ ...now, ...part }));
  return (
    <form class="inline" onSubmit={onSubmit(() => props.onSave(offer, url))}>
      <Field label="Poste" required value={offer.title} onValue={(title) => change({ title })} />
      <Field label="Entreprise" value={offer.company} onValue={(company) => change({ company })} />
      {props.pasted && (
        <>
          <Field label="Lien de l’annonce" required value={url} onValue={setUrl} placeholder="https://" />
          <div class="field">
            <label for="annonce">Texte de l’annonce</label>
            <textarea id="annonce" rows={8} required maxLength={20000} value={offer.description}
              onInput={(event) => change({ description: event.currentTarget.value })} />
          </div>
        </>
      )}
      {props.children}
      <Submit busy={props.busy}>Préparer ma candidature</Submit>
    </form>
  );
}

function LetterCard({ version, open }: { version: Version; open: boolean }) {
  const [copied, setCopied] = useState(false);
  return (
    <details class="card" open={open}>
      <summary>Votre lettre</summary>
      <div class="letter">
        {highlight(version.letter, version.findings).map((part, i) => (part.finding ? <mark key={i}>{part.text}</mark> : part.text))}
      </div>
      <button type="button" class="link" onClick={() => void navigator.clipboard.writeText(version.letter).then(() => setCopied(true))}>
        {copied ? 'Lettre copiée' : 'Copier la lettre'}
      </button>
    </details>
  );
}

function Question(props: { ask: Ask; busy: boolean; left: number; onReply: (text: string, remember: boolean) => void; onSkip: () => void }) {
  const { ask, busy } = props;
  const [text, setText] = useState(ask.refused ?? '');
  const [remember, setRemember] = useState(ask.control !== 'long');
  const [wrong, setWrong] = useState(false);
  const canRemember = !ask.private && !ask.identity && !ask.local;
  const send = (value: string) => {
    if (fit({ control: ask.control, options: ask.options, max: null }, value) === null) setWrong(true);
    else props.onReply(value.trim(), canRemember && remember);
  };
  const [picked, setPicked] = useState<string[]>([]);
  const buttons = ask.control === 'choice' && ask.options.length <= 8;
  return (
    <div class="ask">
      <Says>
        <p>{ask.label}{props.left > 1 && <span class="hint left">{` encore ${props.left} questions`}</span>}</p>
        {ask.private && <p class="hint">Cette réponse reste ici le temps de remplir la page. Elle n’est ni envoyée à l’IA ni enregistrée.</p>}
        {ask.identity && <p class="hint">Je la garderai dans votre profil.</p>}
        {ask.refused && <p class="hint">Ma réponse ne convient pas à cette case, pouvez-vous la corriger ?</p>}
      </Says>
      {ask.control === 'many' ? (
        <form onSubmit={onSubmit(() => send(picked.join(AND)))}>
          <Choices legend="Plusieurs réponses possibles" options={ask.options.map((o) => [o, o] as const)} value={picked} onValue={setPicked} />
          <Submit busy={busy}>Répondre</Submit>
        </form>
      ) : buttons ? (
        <div class="row">
          {ask.options.map((option) => <button key={option} type="button" disabled={busy} onClick={() => send(option)}>{option}</button>)}
        </div>
      ) : (
        <form onSubmit={onSubmitText(send)}>
          {ask.control === 'long' ? (
            <textarea aria-label={ask.label} rows={4} value={text} onInput={(event) => setText(event.currentTarget.value)} />
          ) : ask.control === 'choice' ? (
            <select aria-label={ask.label} value={text} onChange={(event) => setText(event.currentTarget.value)}>
              <option value="">Choisir</option>
              {ask.options.map((option) => <option key={option} value={option}>{option}</option>)}
            </select>
          ) : (
            <input {...({ type: ask.control === 'date' ? 'date' : 'text' } as Record<string, unknown>)} aria-label={ask.label} value={text}
              onInput={(event) => setText(event.currentTarget.value)} />
          )}
          {wrong && <p class="hint" role="alert">{ask.control === 'number' ? 'Un seul nombre est attendu.' : 'Cette réponse ne convient pas à la case.'}</p>}
          <Submit busy={busy}>Répondre</Submit>
        </form>
      )}
      <div class="under">
        {canRemember && (
          <label class="confirm">
            <input type="checkbox" checked={remember} onChange={(event) => setRemember(event.currentTarget.checked)} />
            Retenir pour les prochaines fois
          </label>
        )}
        <button type="button" class="link" disabled={busy} onClick={props.onSkip}>Passer</button>
      </div>
    </div>
  );
}

/** Dernière relecture. Rien n'est écrit dans la page avant ce clic. */
function Confirm(props: {
  version: Version;
  fields: FormField[];
  local: Record<string, string>;
  page: Page;
  busy: boolean;
  stale: boolean;
  approved: boolean;
  onFill: (confirmed: boolean) => void;
  onApprove: (confirmed: boolean) => void;
  onAnswer: (question: string, answer: string | null) => void;
  onRead: () => void;
}) {
  const { version, fields, busy } = props;
  const [checked, setChecked] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const flagged = version.findings.length > 0 && !props.approved;
  const form = fields.length > 0;
  const shown = version.answers.filter((a) => a.answer && fields.some((f) => f.label === a.question));
  return (
    <>
      {shown.length > 0 && (
        <details class="card" open>
          <summary>Vos réponses</summary>
          <dl class="answers">
            {shown.map((item) => (
              <div key={item.question}>
                <dt>{item.question}</dt>
                {editing === item.question ? (
                  <dd><EditAnswer value={item.answer ?? ''} options={item.options ?? []} busy={busy}
                    onSave={(text) => { setEditing(null); props.onAnswer(item.question, text || null); }} /></dd>
                ) : (
                  <dd>{item.answer} <button type="button" class="link" onClick={() => setEditing(item.question)}>Modifier</button></dd>
                )}
              </div>
            ))}
          </dl>
        </details>
      )}
      {flagged && (
        <div class="note warning">
          <p><strong>À vérifier.</strong> Votre parcours ne justifie pas : {[...new Set(version.findings.map((f) => f.excerpt))].join(', ')}.</p>
          <label class="confirm">
            <input type="checkbox" checked={checked} onChange={(event) => setChecked(event.currentTarget.checked)} />
            J’ai vérifié, c’est exact.
          </label>
        </div>
      )}
      {props.stale ? (
        <Says>La page a changé depuis ma lecture. Cliquez de nouveau sur mon icône quand le formulaire est affiché.</Says>
      ) : form ? (
        <>
          <Says>Tout est prêt. Relisez, puis je remplis la page. Je n’envoie rien, c’est vous qui cliquerez sur le bouton du site.</Says>
          <button type="button" class="primary wide" disabled={busy || (flagged && !checked)} onClick={() => props.onFill(checked)}>Remplir la page</button>
        </>
      ) : (
        <>
          <Says>
            {props.page.state === 'read' && props.page.scan.frame ? (
              <FrameAccess url={props.page.scan.frame} onAllowed={props.onRead} />
            ) : (
              <p>Ouvrez le formulaire de candidature, souvent avec le bouton « Postuler », puis cliquez sur mon icône. Je le remplirai.</p>
            )}
          </Says>
          {!props.approved && (
            <button type="button" disabled={busy || (flagged && !checked)} onClick={() => props.onApprove(checked)}>Valider la lettre et la recopier moi-même</button>
          )}
        </>
      )}
    </>
  );
}

function EditAnswer(props: { value: string; options: string[]; busy: boolean; onSave: (text: string) => void }) {
  const [text, setText] = useState(props.value);
  return (
    <form onSubmit={onSubmitText((value) => props.onSave(value.trim()))}>
      {props.options.length ? (
        <select aria-label="Réponse" value={text} onChange={(event) => setText(event.currentTarget.value)}>
          {props.options.map((option) => <option key={option} value={option}>{option}</option>)}
        </select>
      ) : (
        <textarea aria-label="Réponse" rows={3} value={text} onInput={(event) => setText(event.currentTarget.value)} />
      )}
      <Submit busy={props.busy}>Enregistrer</Submit>
    </form>
  );
}

/** Beaucoup d'entreprises affichent le formulaire de leur logiciel de recrutement dans leur page. */
function FrameAccess({ url, onAllowed }: { url: string; onAllowed: () => void }) {
  const [useless, setUseless] = useState(false);
  useEffect(() => void isFrameAllowed(url).then(setUseless), [url]);
  const direct = <a href={url} target="_blank" rel="noreferrer">ouvrez-le dans son propre onglet</a>;
  // L'accès est donné, mais aucun formulaire n'y a été reconnu.
  if (useless) return <p>Je ne reconnais pas de formulaire dans cette page. S’il est affiché, {direct}, puis cliquez sur mon icône.</p>;
  return (
    <>
      <p>Le formulaire vient d’un autre site, <strong>{new URL(url).hostname}</strong>, affiché dans cette page. Votre navigateur va vous demander si je peux y accéder.</p>
      <button type="button" class="primary" onClick={() => void allowFrame(url).then((ok) => ok && onAllowed(), () => setUseless(true))}>Accéder au formulaire</button>
    </>
  );
}

function Report({ done, todo, onShow }: { done: number; todo: Todo[]; onShow?: () => Promise<boolean> }) {
  const [copied, setCopied] = useState('');
  const [lost, setLost] = useState(false);
  return (
    <Says done>
      <p><strong>{done > 1 ? `J’ai rempli ${done} cases` : done ? 'J’ai rempli une case' : 'Je n’ai rien pu remplir'}</strong>{done > 0 && ', entourées en orange dans la page'}.</p>
      {todo.length > 0 && (
        <>
          <p>Il vous reste :</p>
          <ul class="todo">
            {todo.map((item) => (
              <li key={item.label}>
                {item.label}<span class="hint"> {item.why}</span>
                {item.text && (
                  <button type="button" class="link" onClick={() => void navigator.clipboard.writeText(item.text ?? '').then(() => setCopied(item.label))}>
                    {copied === item.label ? 'Copié' : 'Copier'}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      <p>Relisez la page, puis envoyez votre candidature. S’il y a une étape suivante, passez-y et cliquez sur « Relire la page ».</p>
      {onShow && <button type="button" class="wide" onClick={() => void onShow().then((found) => setLost(!found))}>M’amener au bouton d’envoi</button>}
      {lost && <p class="hint">Je ne trouve pas ce bouton, il est sans doute en bas de la page.</p>}
    </Says>
  );
}

function Composer({ busy, onSend }: { busy: boolean; onSend: (text: string) => void }) {
  const [text, setText] = useState('');
  const send = (typed: string) => {
    const value = typed.trim();
    if (value.length < 2) return;
    setText('');
    onSend(value);
  };
  return (
    <form class="composer" onSubmit={onSubmitText(send)}>
      <input aria-label="Demander un changement dans la lettre" placeholder="Raccourcis la lettre, insiste sur…" maxLength={500}
        value={text} onInput={(event) => setText(event.currentTarget.value)} />
      <button type="submit" disabled={busy}>Envoyer</button>
    </form>
  );
}
