import { useState } from 'preact/hooks';
import {
  type Application,
  type ApplicationSummary,
  type Version,
  approve,
  getApplication,
  getApplications,
  markSent,
  saveVersion,
  setFollowUp,
  setStatus,
} from '../lib/client';
import { day, failure, highlight, label } from '../lib/text';
import { ErrorNote, Field, Loading, Note, Submit, onSubmit, useAction, useLoad } from './kit';

export function ApplicationList({ onOpen }: { onOpen: (id: string) => void }) {
  const { value: list, problem, reload } = useLoad(getApplications, 'applications');
  if (problem) return <ErrorNote problem={problem} retry={reload} />;
  if (!list) return <Loading />;
  const groups: [string, (item: ApplicationSummary) => boolean][] = [
    ['À terminer', (a) => ['preparing', 'to_review', 'approved', 'failed'].includes(a.status)],
    ['En cours', (a) => ['sent', 'interview', 'offer_received'].includes(a.status)],
    ['Closes', (a) => ['declined', 'withdrawn'].includes(a.status)],
  ];
  return (
    <>
      <h1>Candidatures</h1>
      {!list.length && <Note>Aucune candidature pour l’instant. Ouvrez une offre, puis cliquez sur l’icône d’Enunclic.</Note>}
      {groups.map(([title, keep]) => {
        const items = list.filter(keep);
        return items.length ? (
          <section key={title}>
            <h2>{title}</h2>
            <ul class="applications">
              {items.map((item) => (
                <li key={item.id}>
                  <button type="button" onClick={() => onOpen(item.id)}>
                    <strong>{item.offer.title}</strong>
                    <span>{item.offer.company ?? 'Entreprise non précisée'}</span>
                    <span class={`status ${item.status}`}>{label(item.status)}</span>
                    {item.follow_up && <span class="due">Relance le {day(item.follow_up.due_on)}</span>}
                  </button>
                </li>
              ))}
            </ul>
          </section>
        ) : null;
      })}
    </>
  );
}

export function ApplicationView({ id, onBack }: { id: string; onBack: () => void }) {
  const { value, problem, reload, setValue } = useLoad(() => getApplication(id), id, (a) => a.status === 'preparing', 1500);
  if (problem) return <ErrorNote problem={problem} retry={reload} />;
  if (!value) return <Loading />;
  const version = value.versions.find((v) => v.id === value.approved_version_id) ?? value.versions[0];
  return (
    <article class="application">
      <button type="button" class="link" onClick={onBack}>Retour</button>
      <h1>{value.offer.title}</h1>
      <p class="where">
        {value.offer.company ?? 'Entreprise non précisée'}, <a href={value.offer.url} target="_blank" rel="noreferrer">lire l’offre</a>
      </p>
      <p class={`status ${value.status}`}>{label(value.status)}</p>
      {value.status === 'preparing' && <Loading>Rédaction de votre lettre, moins d’une minute en général</Loading>}
      {value.status === 'failed' && <Note>{failure(value.error_code)}</Note>}
      {version && (
        <Letter key={`${version.id}-${value.status}`} application={value} version={version} onChanged={setValue} />
      )}
      {['sent', 'interview', 'offer_received'].includes(value.status) && (
        <Tracking application={value} onChanged={setValue} />
      )}
    </article>
  );
}

type Changed = (application: Application) => void;

function Letter(props: { application: Application; version: Version; onChanged: Changed }) {
  const { application, version, onChanged } = props;
  const { busy, problem, run } = useAction();
  const [editing, setEditing] = useState(false);
  const [checked, setChecked] = useState(false);
  const [copied, setCopied] = useState(false);
  const findings = version.findings;
  const act = (action: () => Promise<Application>) => run(async () => onChanged(await action()));

  if (editing) {
    return <LetterForm version={version} busy={busy} problem={problem} onCancel={() => setEditing(false)}
      onSave={(letter, answers) => act(() => saveVersion(application.id, letter, answers))} />;
  }
  const reviewing = application.status === 'to_review';
  const approved = application.status === 'approved';
  return (
    <>
      {reviewing && findings.length > 0 && (
        <div class="note warning">
          <p>
            <strong>À vérifier avant d’approuver.</strong> Votre profil ne justifie pas ces éléments :{' '}
            {[...new Set(findings.map((f) => f.excerpt))].join(', ')}.
          </p>
        </div>
      )}
      <div class="letter">
        {highlight(version.letter, findings).map((segment, i) =>
          segment.finding && !approved
            ? <mark key={i} title={`« ${segment.finding.excerpt} » ne figure pas dans votre profil`}>{segment.text}</mark>
            : segment.text,
        )}
      </div>
      {version.answers.length > 0 && (
        <dl class="answers">
          {version.answers.map((item) => (
            <div key={item.question}>
              <dt>{item.question}</dt>
              <dd>{item.answer ?? <em>À compléter, votre profil ne donne pas la réponse.</em>}</dd>
            </div>
          ))}
        </dl>
      )}
      <ErrorNote problem={problem} />
      {reviewing && (
        <>
          {findings.length > 0 && (
            <label class="confirm">
              <input type="checkbox" checked={checked} onChange={(event) => setChecked(event.currentTarget.checked)} />
              J’ai vérifié les passages surlignés, ils sont exacts.
            </label>
          )}
          <div class="row">
            <button type="button" class="primary" disabled={busy || (findings.length > 0 && !checked)}
              onClick={() => act(() => approve(application.id, version.id, checked))}>
              Approuver cette lettre
            </button>
            <button type="button" disabled={busy} onClick={() => setEditing(true)}>Modifier</button>
          </div>
        </>
      )}
      {approved && (
        <div class="note">
          <p>Copiez la lettre sur le site de l’offre, joignez votre CV et envoyez vous-même votre candidature.</p>
          <div class="row">
            <button type="button" class="primary"
              onClick={() => run(async () => { await navigator.clipboard.writeText(version.letter); setCopied(true); })}>
              {copied ? 'Lettre copiée' : 'Copier la lettre'}
            </button>
            <button type="button" disabled={busy} onClick={() => act(() => markSent(application.id))}>Je l’ai envoyée</button>
          </div>
          <button type="button" class="link" disabled={busy} onClick={() => setEditing(true)}>Modifier encore</button>
        </div>
      )}
    </>
  );
}

function LetterForm(props: {
  version: Version;
  busy: boolean;
  problem: ReturnType<typeof useAction>['problem'];
  onSave: (letter: string, answers: (string | null)[]) => void;
  onCancel: () => void;
}) {
  const [letter, setLetter] = useState(props.version.letter);
  const [answers, setAnswers] = useState(props.version.answers.map((a) => a.answer ?? ''));
  return (
    <form onSubmit={onSubmit(() => props.onSave(letter, answers.map((a) => a.trim() || null)))}>
      <div class="field">
        <label for="lettre">Votre lettre</label>
        <textarea id="lettre" rows={18} required value={letter} onInput={(event) => setLetter(event.currentTarget.value)} />
      </div>
      {props.version.answers.map((item, i) => (
        <Field key={item.question} label={item.question} value={answers[i] ?? ''}
          onValue={(value) => setAnswers((all) => all.map((old, j) => (i === j ? value : old)))} />
      ))}
      <ErrorNote problem={props.problem} />
      <div class="row">
        <Submit busy={props.busy}>Enregistrer</Submit>
        <button type="button" onClick={props.onCancel}>Annuler</button>
      </div>
    </form>
  );
}

const NEXT: Record<string, [string, string][]> = {
  sent: [['interview', 'J’ai un entretien'], ['declined', 'Refusée'], ['withdrawn', 'J’abandonne']],
  interview: [['offer_received', 'J’ai une proposition'], ['declined', 'Refusée'], ['withdrawn', 'J’abandonne']],
  offer_received: [['declined', 'Sans suite'], ['withdrawn', 'Je décline']],
};

function Tracking({ application, onChanged }: { application: Application; onChanged: Changed }) {
  const { busy, problem, run } = useAction();
  const [date, setDate] = useState('');
  const [note, setNote] = useState('');
  const act = (action: () => Promise<Application>) => run(async () => onChanged(await action()));
  const planned = application.follow_up;
  return (
    <section>
      <h2>Et ensuite ?</h2>
      <div class="row">
        {NEXT[application.status]?.map(([status, text]) => (
          <button key={status} type="button" disabled={busy} onClick={() => act(() => setStatus(application.id, status))}>{text}</button>
        ))}
      </div>
      {planned ? (
        <Note>
          <p>Relance prévue le {day(planned.due_on)}{planned.note ? ` : ${planned.note}` : '.'}</p>
          <button type="button" class="link" disabled={busy} onClick={() => act(() => setFollowUp(application.id, null, null))}>C’est fait</button>
        </Note>
      ) : (
        <form class="inline" onSubmit={onSubmit(() => void act(() => setFollowUp(application.id, date, note.trim() || null)))}>
          <Field label="Me relancer le" type="date" required value={date} onValue={setDate} />
          <Field label="Note" value={note} onValue={setNote} />
          <Submit busy={busy}>Prévoir la relance</Submit>
        </form>
      )}
      <ErrorNote problem={problem} />
    </section>
  );
}
