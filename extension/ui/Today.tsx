import { type SelectionItem, decide, getToday, prepare } from '../lib/client';
import { day, label, salary } from '../lib/text';
import { ErrorNote, Loading, Note, useAction, useLoad } from './kit';

export function TodayView({ onOpen }: { onOpen: (application: string) => void }) {
  const { value: today, problem, reload, setValue } = useLoad(getToday, 'today', (t) => t.status === 'pending', 15_000);
  if (problem) return <ErrorNote problem={problem} retry={reload} />;
  if (!today) return <Loading />;
  const left = today.items.filter((item) => item.decision !== 'rejected');
  return (
    <>
      <h1>{capital(new Date(`${today.date}T12:00:00`).toLocaleDateString('fr-FR', { weekday: 'long', day: 'numeric', month: 'long' }))}</h1>
      {today.status === 'pending' ? (
        <Note>
          <p><strong>Pas encore de sélection.</strong></p>
          <p>Elle est préparée chaque matin. S’il n’y a aucune offre compatible, rien ne vous est proposé.</p>
        </Note>
      ) : (
        <p class="lead">
          {left.length ? `${left.length} ${left.length > 1 ? 'offres retenues' : 'offre retenue'} pour vous.` : 'Vous avez écarté toutes les offres du jour. À demain.'}
        </p>
      )}
      <ol class="offers">
        {left.map((item) => (
          <OfferCard key={item.rank} item={item} onOpen={onOpen}
            onRejected={() => setValue({
              ...today,
              items: today.items.map((other) => (other.rank === item.rank ? { ...other, decision: 'rejected' } : other)),
            })} />
        ))}
      </ol>
    </>
  );
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

function OfferCard(props: { item: SelectionItem; onOpen: (id: string) => void; onRejected: () => void }) {
  const { item } = props;
  const { offer } = item;
  const { busy, problem, run } = useAction();
  const facts = [
    offer.contract_type && label(offer.contract_type),
    offer.remote_mode && label(offer.remote_mode),
    salary(offer.salary_min_eur, offer.salary_max_eur),
  ].filter(Boolean);
  return (
    <li class="offer">
      <header>
        <div>
          <h2>{offer.title}</h2>
          <p class="where">{[offer.company ?? 'Entreprise non précisée', offer.location].filter(Boolean).join(', ')}</p>
        </div>
        <p class="score" aria-label={`Compatibilité ${item.score} sur 100`}>{item.score}</p>
      </header>
      {facts.length > 0 && <p class="terms-line">{facts.join(' · ')}</p>}
      <ul class="reasons">
        {item.reasons.map((reason) => (
          <li key={reason.text} class={reason.kind}>
            <span class="sr">{reason.kind === 'match' ? 'Point fort : ' : 'À noter : '}</span>
            {reason.text}
          </li>
        ))}
      </ul>
      {item.to_check.length > 0 && (
        <p class="to-check">Non précisé dans l’offre : {item.to_check.map(label).join(', ')}.</p>
      )}
      <ErrorNote problem={problem} />
      <div class="row">
        <button type="button" class="primary" disabled={busy}
          onClick={() => run(async () => {
            const { id } = await prepare(offer.id);
            await decide(item.rank, 'kept');
            props.onOpen(id);
          })}>
          {item.decision === 'kept' ? 'Voir la candidature' : 'Préparer ma candidature'}
        </button>
        {item.decision !== 'kept' && (
          <button type="button" disabled={busy}
            onClick={() => run(async () => { await decide(item.rank, 'rejected'); props.onRejected(); })}>
            Écarter
          </button>
        )}
      </div>
      <p class="source">
        <a href={offer.url} target="_blank" rel="noreferrer">Lire l’offre</a>
        {' '}sur {label(offer.source)}
        {offer.source_updated_at && `, mise à jour le ${day(offer.source_updated_at)}`}
      </p>
    </li>
  );
}
