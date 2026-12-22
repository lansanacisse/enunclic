import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useId, useRef, useState } from 'preact/hooks';
import { ApiError } from '../lib/client';
import type { Problem } from '../lib/protocol';

const UNKNOWN: Problem = {
  code: 'unknown',
  title: 'Une erreur inattendue est survenue. Réessayez.',
  status: 0,
};
export const toProblem = (error: unknown) => (error instanceof ApiError ? error.problem : UNKNOWN);

/** Appelé quand une action découvre que la session a expiré. */
export const onSignedOut = { run: () => {} };

/** Lance une action en suivant son attente et son erreur. */
export function useAction() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const run = useCallback(async (action: () => Promise<unknown>) => {
    setBusy(true);
    setProblem(null);
    try {
      await action();
    } catch (error) {
      const found = toProblem(error);
      if (found.code === 'invalid_session') onSignedOut.run();
      else setProblem(found);
    } finally {
      setBusy(false);
    }
  }, []);
  return { busy, problem, run, setProblem };
}

/** Charge une valeur, et la recharge toutes les `everyMs` tant que `again` le demande. */
export function useLoad<T>(load: () => Promise<T>, key: unknown, again?: (value: T) => boolean, everyMs = 2000) {
  const [value, setValue] = useState<T | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [turn, setTurn] = useState(0);
  const latest = useRef({ load, again });
  latest.current = { load, again };
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let delay = everyMs;
    const step = async () => {
      try {
        const next = await latest.current.load();
        if (stopped) return;
        setValue(next);
        setProblem(null);
        if (latest.current.again?.(next)) {
          timer = setTimeout(step, delay);
          delay = Math.min(delay * 1.5, 30_000);
        }
      } catch (error) {
        if (stopped) return;
        const found = toProblem(error);
        if (found.code === 'invalid_session') onSignedOut.run();
        else setProblem(found);
      }
    };
    void step();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [key, turn, everyMs]);
  return { value, problem, setValue, reload: () => setTurn((n) => n + 1) };
}

export function ErrorNote({ problem, retry }: { problem: Problem | null; retry?: () => void }) {
  if (!problem) return null;
  const fields = problem.errors ?? [];
  return (
    <div class="note error" role="alert">
      <p>{fields.length ? fields.map((e) => sentence(e.message)).join(' ') : sentence(problem.title)}</p>
      {retry && (
        <button type="button" class="link" onClick={retry}>
          Réessayer
        </button>
      )}
    </div>
  );
}

function sentence(text: string): string {
  const full = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(full) ? full : `${full}.`;
}

export const Note = ({ children }: { children: ComponentChildren }) => <div class="note">{children}</div>;

export const Loading = ({ children = 'Chargement' }: { children?: ComponentChildren }) => (
  <p class="loading" role="status">
    {children}
  </p>
);

type FieldProps = {
  type?: 'text' | 'email' | 'password' | 'tel' | 'date';
  inputMode?: 'numeric';
  autocomplete?: string;
  placeholder?: string;
  required?: boolean;
  onBlur?: (event: FocusEvent) => void;
  onKeyDown?: (event: KeyboardEvent) => void;
  label: string;
  hint?: string;
  value: string;
  onValue: (value: string) => void;
};

export function Field({ label, hint, value, onValue, ...input }: FieldProps) {
  const id = useId();
  const attributes = input as Record<string, unknown>;
  return (
    <div class="field">
      <label for={id}>{label}</label>
      <input
        {...attributes}
        id={id}
        value={value}
        aria-describedby={hint ? `${id}-aide` : undefined}
        onInput={(event) => onValue(event.currentTarget.value)}
      />
      {hint && (
        <p class="hint" id={`${id}-aide`}>
          {hint}
        </p>
      )}
    </div>
  );
}

/** Choix multiples affichés comme des cases. */
export function Choices<T extends string>(props: {
  legend: string;
  options: readonly (readonly [T, string])[];
  value: readonly T[];
  onValue: (value: T[]) => void;
}) {
  const { legend, options, value, onValue } = props;
  return (
    <fieldset class="choices">
      <legend>{legend}</legend>
      {options.map(([key, text]) => (
        <label key={key}>
          <input
            type="checkbox"
            checked={value.includes(key)}
            onChange={(event) =>
              onValue(event.currentTarget.checked ? [...value, key] : value.filter((v) => v !== key))
            }
          />
          <span>{text}</span>
        </label>
      ))}
    </fieldset>
  );
}

/** Liste de textes courts, ajoutés un par un. */
export function Tags(props: {
  label: string;
  hint?: string;
  value: readonly string[];
  onValue: (value: string[]) => void;
}) {
  const [draft, setDraft] = useState('');
  const { label, hint, value, onValue } = props;
  // On lit le champ plutôt que l'état, qui peut avoir une frappe de retard.
  const add = (event: Event) => {
    const text = (event.currentTarget as HTMLInputElement).value.trim();
    if (text.length >= 2 && !value.includes(text)) onValue([...value, text]);
    setDraft('');
  };
  return (
    <div>
      <Field
        label={label}
        hint={hint}
        value={draft}
        onValue={setDraft}
        // Quitter le champ suffit : personne ne devine qu'il faut valider.
        onBlur={add}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            add(event);
          }
        }}
      />
      <TagList value={value} onRemove={(item) => onValue(value.filter((v) => v !== item))} />
    </div>
  );
}

export function TagList({ value, onRemove }: { value: readonly string[]; onRemove: (item: string) => void }) {
  if (!value.length) return null;
  return (
    <ul class="tags">
      {value.map((item) => (
        <li key={item}>
          {item}
          <button type="button" aria-label={`Retirer ${item}`} onClick={() => onRemove(item)}>
            ×
          </button>
        </li>
      ))}
    </ul>
  );
}

export function Submit({ busy, children }: { busy: boolean; children: ComponentChildren }) {
  return (
    <button type="submit" class="primary" disabled={busy}>
      {busy ? 'Un instant' : children}
    </button>
  );
}

export const onSubmit = (action: () => void) => (event: Event) => {
  event.preventDefault();
  action();
};

/** Formulaire d'un seul champ : on lit la case elle-même, l'état peut avoir une frappe de retard. */
export const onSubmitText = (action: (text: string) => void) => (event: Event) => {
  event.preventDefault();
  const field = (event.currentTarget as HTMLFormElement).querySelector<HTMLInputElement>('input, textarea, select');
  action(field?.value ?? '');
};
