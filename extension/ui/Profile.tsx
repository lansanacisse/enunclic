import { useEffect, useState } from 'preact/hooks';
import {
  type Criteria,
  type CvImport,
  type Fact,
  type FactContent,
  type Identity,
  type Profile,
  addFact,
  changeFact,
  confirmFact,
  getCvImport,
  getProfile,
  getSavedAnswers,
  removeFact,
  removeSavedAnswer,
  searchCommunes,
  setCriteria,
  setIdentity,
  uploadCv,
} from '../lib/client';
import { DAILY_SELECTION } from '../lib/features';
import type { Commune } from '../lib/protocol';
import { describeFact, failure } from '../lib/text';
import { Choices, ErrorNote, Field, Loading, Note, Submit, TagList, Tags, onSubmit, useAction, useLoad } from './kit';

const EMPTY: NonNullable<Criteria['private']> = {
  min_salary_eur: null,
  expected_salary_eur: null,
  current_employer: null,
  excluded_companies: [],
};
const text = (value: string | null | undefined) => value ?? '';
const orNull = (value: string) => value.trim() || null;

export function IdentityForm(props: {
  identity: Identity;
  criteria: Criteria;
  onSaved: () => void;
  submit?: string;
}) {
  const { identity, criteria, onSaved } = props;
  const [first, setFirst] = useState(text(identity.first_name));
  const [last, setLast] = useState(text(identity.last_name));
  const [phone, setPhone] = useState(text(identity.phone));
  const [city, setCity] = useState(text(identity.city));
  const [employer, setEmployer] = useState(text(criteria.private?.current_employer));
  const { busy, problem, run } = useAction();
  const save = () =>
    run(async () => {
      await setIdentity({
        first_name: orNull(first),
        last_name: orNull(last),
        phone: orNull(phone),
        city: orNull(city),
      });
      await setCriteria({
        ...criteria,
        private: { ...EMPTY, ...criteria.private, current_employer: orNull(employer) },
      });
      onSaved();
    });
  return (
    <form onSubmit={onSubmit(save)}>
      <div class="pair">
        <Field label="Prénom" autocomplete="given-name" required value={first} onValue={setFirst} />
        <Field label="Nom" autocomplete="family-name" required value={last} onValue={setLast} />
      </div>
      <Field label="Employeur actuel" autocomplete="organization" value={employer} onValue={setEmployer}
        hint="Son nom est masqué avant tout envoi à l’IA. Laissez vide si vous n’êtes pas en poste." />
      <div class="pair">
        <Field label="Téléphone" type="tel" autocomplete="tel" value={phone} onValue={setPhone} />
        <Field label="Ville" autocomplete="address-level2" value={city} onValue={setCity} />
      </div>
      <ErrorNote problem={problem} />
      <Submit busy={busy}>{props.submit ?? 'Enregistrer'}</Submit>
    </form>
  );
}

const CONTRACTS = [
  ['cdi', 'CDI'], ['cdd', 'CDD'], ['freelance', 'Freelance'], ['interim', 'Intérim'],
  ['alternance', 'Alternance'], ['stage', 'Stage'],
] as const;
const REMOTE = [['sur_site', 'Sur site'], ['hybride', 'Hybride'], ['total', 'Télétravail total']] as const;
const SECTORS = [
  ['64', 'Banque'], ['65', 'Assurance'], ['70', 'Conseil'], ['62', 'Services informatiques'], ['78', 'Intérim et recrutement'],
  ['47', 'Commerce de détail'], ['84', 'Administration publique'], ['25', 'Métallurgie et armement'], ['92', 'Jeux d’argent'],
] satisfies [string, string][];

export function CriteriaForm(props: { criteria: Criteria; onSaved: () => void; submit?: string }) {
  const [draft, setDraft] = useState(props.criteria);
  const [minimum, setMinimum] = useState(text(props.criteria.private?.min_salary_eur?.toString()));
  const { busy, problem, run, setProblem } = useAction();
  const change = (part: Partial<Criteria>) => setDraft((current) => ({ ...current, ...part }));
  const hidden = { ...EMPTY, ...draft.private };
  const save = () => {
    if (!draft.job_titles.length) {
      setProblem({ code: 'local', status: 0, title: 'Ajoutez au moins un métier recherché' });
      return;
    }
    void run(async () => {
      const amount = Number(minimum.replace(/\D/g, ''));
      await setCriteria({ ...draft, private: { ...hidden, min_salary_eur: amount || null } });
      props.onSaved();
    });
  };
  return (
    <form onSubmit={onSubmit(save)}>
      <Tags label="Métier recherché" hint="Par exemple « Contrôleur de gestion ». Ajoutez-en plusieurs avec Entrée."
        value={draft.job_titles} onValue={(job_titles) => change({ job_titles })} />
      <Places value={draft.locations ?? []} onValue={(locations) => change({ locations })} />
      <Choices legend="Contrats acceptés" options={CONTRACTS} value={draft.contract_types}
        onValue={(contract_types) => change({ contract_types })} />
      <Choices legend="Organisation acceptée" options={REMOTE} value={draft.remote_modes}
        onValue={(remote_modes) => change({ remote_modes })} />
      <Field label="Salaire minimum, brut annuel en euros" inputMode="numeric" placeholder="55000" value={minimum} onValue={setMinimum}
        hint="Une offre sans salaire affiché n’est pas écartée, elle est signalée." />
      <details>
        <summary>Exclure des secteurs ou des entreprises</summary>
        <Choices legend="Secteurs exclus" options={SECTORS} value={draft.excluded_sectors ?? []}
          onValue={(excluded_sectors) => change({ excluded_sectors })} />
        <Tags label="Entreprises exclues" value={hidden.excluded_companies ?? []}
          onValue={(excluded_companies) => change({ private: { ...hidden, excluded_companies } })} />
      </details>
      <ErrorNote problem={problem} />
      <Submit busy={busy}>{props.submit ?? 'Enregistrer'}</Submit>
    </form>
  );
}

type Place = NonNullable<Criteria['locations']>[number];

function Places({ value, onValue }: { value: Place[]; onValue: (value: Place[]) => void }) {
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<Commune[]>([]);
  const [radius, setRadius] = useState(value[0]?.radius_km ?? 30);
  const { problem, run } = useAction();
  useEffect(() => {
    setFound([]);
    if (query.trim().length < 2) return;
    let stale = false;
    const timer = setTimeout(
      () => void run(async () => {
        const result = await searchCommunes(query.trim());
        if (!stale) setFound(result);
      }),
      300,
    );
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [query]);
  const add = ({ insee_code, label, lat, lon }: Commune) => {
    if (!value.some((place) => place.insee_code === insee_code)) {
      onValue([...value, { insee_code, label, lat, lon, radius_km: radius }]);
    }
    setQuery('');
  };
  return (
    <div>
      <Field label="Lieu" hint="Sans lieu, toute la France est acceptée." autocomplete="off" value={query} onValue={setQuery} />
      {found.length > 0 && (
        <ul class="suggestions">
          {found.map((commune) => (
            <li key={commune.insee_code}>
              <button type="button" onClick={() => add(commune)}>
                {commune.label} <span>{commune.department}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <ErrorNote problem={problem} />
      <TagList value={value.map((place) => place.label)}
        onRemove={(name) => onValue(value.filter((place) => place.label !== name))} />
      {value.length > 0 && (
        <div class="field">
          <label for="rayon">Rayon : {radius} km</label>
          <input id="rayon" type="range" min={0} max={200} step={5} value={radius}
            onInput={(event) => {
              const radius_km = Number(event.currentTarget.value);
              setRadius(radius_km);
              onValue(value.map((place) => ({ ...place, radius_km })));
            }} />
        </div>
      )}
    </div>
  );
}

const MAX_CV = 5 * 1024 * 1024;

export function CvUpload({ onRead }: { onRead: () => void }) {
  const [id, setId] = useState<string | null>(null);
  const { busy, problem, run, setProblem } = useAction();
  const send = (file: File | undefined) => {
    if (!file) return;
    if (file.size > MAX_CV) {
      setProblem({ code: 'local', status: 0, title: 'Ce fichier dépasse 5 Mo' });
      return;
    }
    void run(async () => setId((await uploadCv(file)).id));
  };
  return (
    <div>
      <label class={`drop ${busy || id ? 'busy' : ''}`}>
        <span>{busy ? 'Envoi du CV' : 'Choisir un CV en PDF'}</span>
        <input type="file" accept="application/pdf,.pdf" disabled={busy || !!id}
          onChange={(event) => send(event.currentTarget.files?.[0])} />
      </label>
      <ErrorNote problem={problem} />
      {id && <CvProgress key={id} id={id} onDone={() => { setId(null); onRead(); }} onFailed={() => setId(null)} />}
    </div>
  );
}

const reading = (state: CvImport) => state.status === 'pending' || state.status === 'running';

function CvProgress({ id, onDone, onFailed }: { id: string; onDone: () => void; onFailed: () => void }) {
  const { value, problem, reload } = useLoad(() => getCvImport(id), id, reading, 1000);
  useEffect(() => {
    if (value?.status === 'done') onDone();
  }, [value?.status]);
  if (problem) return <ErrorNote problem={problem} retry={reload} />;
  if (value?.status === 'failed') {
    return (
      <div class="note error" role="alert">
        <p>{failure(value.error_code)}</p>
        <button type="button" class="link" onClick={onFailed}>Choisir un autre fichier</button>
      </div>
    );
  }
  return <Loading>Lecture du CV, moins d’une minute en général</Loading>;
}

const ORDER = ['experience', 'education', 'certification', 'skill', 'language'] as const;
const ADD: Record<(typeof ORDER)[number], string> = {
  experience: 'Ajouter une expérience',
  education: 'Ajouter un diplôme',
  certification: 'Ajouter une certification',
  skill: 'Ajouter une compétence',
  language: 'Ajouter une langue',
};
const HEADINGS: Record<(typeof ORDER)[number], string> = {
  experience: 'Expériences',
  education: 'Formation',
  certification: 'Certifications',
  skill: 'Compétences',
  language: 'Langues',
};

export function Facts({ profile, onChanged }: { profile: Profile; onChanged: () => Promise<unknown> | void }) {
  const { busy, problem, run } = useAction();
  const waiting = profile.facts.filter((fact) => !fact.confirmed_at);
  const act = (action: () => Promise<unknown>) => run(async () => { await action(); await onChanged(); });
  const confirmAll = () => act(async () => { for (const fact of waiting) await confirmFact(fact.id); });
  return (
    <div>
      {waiting.length > 0 && (
        <div class="note review">
          <p>
            <strong>{waiting.length} éléments à relire.</strong> Seul ce que vous confirmez pourra figurer dans une lettre.
            Corrigez ou retirez ce qui est inexact.
          </p>
          <button type="button" class="primary" disabled={busy} onClick={confirmAll}>Tout est exact, confirmer</button>
        </div>
      )}
      <ErrorNote problem={problem} />
      {ORDER.map((kind) => {
        const facts = profile.facts.filter((fact) => fact.content.kind === kind);
        return (
          <section key={kind} class="facts">
            <h3>{HEADINGS[kind]}</h3>
            <ul>
              {facts.map((fact) => (
                <FactRow key={fact.id} fact={fact} busy={busy} act={act}>
                  {kind === 'experience' && (
                    <>
                      <ul>
                        {profile.facts.filter((child) => child.parent_id === fact.id).map((child) => (
                          <FactRow key={child.id} fact={child} busy={busy} act={act} />
                        ))}
                      </ul>
                      <AddFact kind="achievement" label="Ajouter un résultat" act={act} parent={fact.id} />
                    </>
                  )}
                </FactRow>
              ))}
            </ul>
            <AddFact kind={kind} label={ADD[kind]} act={act} />
          </section>
        );
      })}
    </div>
  );
}

type Act = (action: () => Promise<unknown>) => Promise<void>;

function FactRow(props: { fact: Fact; busy: boolean; act: Act; children?: preact.ComponentChildren }) {
  const { fact, busy, act } = props;
  const [editing, setEditing] = useState(false);
  const { title, detail } = describeFact(fact.content);
  if (editing) {
    return (
      <li>
        <FactForm content={fact.content} busy={busy} onCancel={() => setEditing(false)}
          onSave={(content) => act(async () => { await changeFact(fact.id, content); setEditing(false); })} />
        {props.children}
      </li>
    );
  }
  return (
    <li class={fact.confirmed_at ? '' : 'waiting'}>
      <div class="fact">
        <p>
          {title}
          {detail && <span class="detail">{detail}</span>}
        </p>
        <div class="tools">
          {!fact.confirmed_at && (
            <button type="button" class="link" disabled={busy} onClick={() => act(() => confirmFact(fact.id))}>Confirmer</button>
          )}
          <button type="button" class="link" disabled={busy} onClick={() => setEditing(true)}>Modifier</button>
          <button type="button" class="link" disabled={busy} onClick={() => act(() => removeFact(fact.id))}>Retirer</button>
        </div>
      </div>
      {props.children}
    </li>
  );
}

function AddFact(props: { kind: FactContent['kind']; label: string; act: Act; parent?: string }) {
  const [open, setOpen] = useState(false);
  if (!open) {
    return <button type="button" class="link add" onClick={() => setOpen(true)}>{props.label}</button>;
  }
  return (
    <FactForm content={BLANK[props.kind]} busy={false} onCancel={() => setOpen(false)}
      onSave={(content) => props.act(async () => { await addFact(content, props.parent ?? null); setOpen(false); })} />
  );
}

const BLANK: { [K in FactContent['kind']]: FactContent } = {
  experience: { kind: 'experience', title: '', company: '', location: null, start: '', end: null, description: null },
  achievement: { kind: 'achievement', text: '' },
  education: { kind: 'education', degree: '', school: '', year: null },
  skill: { kind: 'skill', name: '' },
  language: { kind: 'language', name: '', level: 'B2' },
  certification: { kind: 'certification', name: '', issuer: null, year: null },
};

/** Champ, intitulé, obligatoire, aide. */
const FIELDS: Record<FactContent['kind'], [string, string, boolean, string?][]> = {
  experience: [
    ['title', 'Poste', true], ['company', 'Entreprise', true], ['location', 'Lieu', false],
    ['start', 'Début', true, 'AAAA-MM ou AAAA'], ['end', 'Fin', false, 'Vide si le poste est en cours'],
  ],
  achievement: [['text', 'Mission ou résultat', true, 'Avec un chiffre si vous en avez un']],
  education: [['degree', 'Diplôme', true], ['school', 'Établissement', true], ['year', 'Année', false]],
  skill: [['name', 'Compétence', true]],
  language: [['name', 'Langue', true], ['level', 'Niveau', true, 'A1, A2, B1, B2, C1, C2 ou natif']],
  certification: [['name', 'Certification', true], ['issuer', 'Organisme', false], ['year', 'Année', false]],
};

function FactForm(props: {
  content: FactContent;
  busy: boolean;
  onSave: (content: FactContent) => void;
  onCancel: () => void;
}) {
  const { content } = props;
  const [draft, setDraft] = useState<Record<string, string>>(() =>
    Object.fromEntries(Object.entries(content).map(([key, value]) => [key, value == null ? '' : String(value)])),
  );
  const save = () => {
    const next: Record<string, unknown> = { ...content };
    for (const [name] of FIELDS[content.kind]) {
      const raw = (draft[name] ?? '').trim();
      next[name] = raw === '' ? null : name === 'year' ? Number(raw) : raw;
    }
    props.onSave(next as unknown as FactContent);
  };
  return (
    <form class="inline" onSubmit={onSubmit(save)}>
      {FIELDS[content.kind].map(([name, label, required, hint]) => (
        <Field key={name} label={label} hint={hint} required={required} value={draft[name] ?? ''}
          onValue={(value) => setDraft((current) => ({ ...current, [name]: value }))} />
      ))}
      <div class="row">
        <Submit busy={props.busy}>Enregistrer</Submit>
        <button type="button" onClick={props.onCancel}>Annuler</button>
      </div>
    </form>
  );
}

/** Réponses que l'utilisateur a demandé de retenir. */
function SavedAnswers() {
  const { value: list, setValue } = useLoad(getSavedAnswers, 'answers');
  const { busy, problem, run } = useAction();
  if (!list?.length) return null;
  return (
    <section>
      <h2>Réponses retenues</h2>
      <p class="hint">Proposées dans les prochains formulaires. Pour en changer une, répondez autrement la prochaine fois.</p>
      <dl class="answers">
        {list.map((item) => (
          <div key={item.id}>
            <dt>{item.question}</dt>
            <dd>{item.answer}{' '}
              <button type="button" class="link" disabled={busy}
                onClick={() => run(async () => { await removeSavedAnswer(item.id); setValue(list.filter((other) => other !== item)); })}>Oublier</button>
            </dd>
          </div>
        ))}
      </dl>
      <ErrorNote problem={problem} />
    </section>
  );
}

export function ProfileView({ criteria, onChanged }: { criteria: Criteria; onChanged: () => void }) {
  const { value: profile, problem, setValue, reload } = useLoad(getProfile, 'profile');
  const [saved, setSaved] = useState('');
  if (problem) return <ErrorNote problem={problem} retry={reload} />;
  if (!profile) return <Loading />;
  const refresh = async () => setValue(await getProfile());
  const done = (what: string) => () => {
    setSaved(what);
    onChanged();
  };
  return (
    <>
      <h1>Profil</h1>
      <section>
        <h2>Parcours</h2>
        <Facts profile={profile} onChanged={refresh} />
        <h3>Importer un autre CV</h3>
        <p class="hint">Vos éléments confirmés sont conservés. Les nouveaux seront à relire.</p>
        <CvUpload onRead={refresh} />
      </section>
      <SavedAnswers />
      {DAILY_SELECTION && <section>
        <h2>Recherche</h2>
        <CriteriaForm key={JSON.stringify(criteria)} criteria={criteria} onSaved={done('Recherche enregistrée.')} />
      </section>}
      <section>
        <h2>Identité</h2>
        <IdentityForm key={JSON.stringify([profile.identity, criteria.private])} identity={profile.identity}
          criteria={criteria} onSaved={done('Identité enregistrée.')} />
      </section>
      <div aria-live="polite">{saved && <Note>{saved}</Note>}</div>
    </>
  );
}
