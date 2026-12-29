// sluurp/react: Sluurp's signals in React, as useState is used.
//
//   const [count, setCount] = useSignal(0);        // a signal of this component's own
//   const [rows] = useSignal(notes);               // one that exists (live(), a store): set is its own
//   const [left] = useSignal(() => seats() - taken()); // what is computed from signals: no set
//   setCount((n) => n + 1);                         // from the value it has now, as useState's set
//
// The component renders again when what it read changes, and only then.
//
//   const notes = useLive("notes", { sort: "-created" });   // a collection's rows, kept current as they change
//   const note = useRow("notes", id);                      // one row
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { collect, effect, readCount, signal, untrack } from "@sluurp/twist/signals";
import { Sluurp } from "@sluurp/client";
import { live, liveRow } from "@sluurp/client/sync";

type Signal<T> = (() => T) & { set?: (value: T) => void };

/** A mistake in how a hook is called: its stack starts at the caller (where it is engines that can), not in here. */
function misuse(message: string, from: Function): Error {
  const error = new Error(message);
  (Error as { captureStackTrace?: (e: Error, f: Function) => void }).captureStackTrace?.(error, from);
  return error;
}

// Made while drawing but not yet on screen, by key: React may throw a drawing away and start it again (a signal
// changed meanwhile), and the second drawing takes the model the first made rather than making, and loading, another.
const pending = new Map<string, { model: unknown; end: () => void; timer: ReturnType<typeof setTimeout> }>();

/**
 * A model of this component's own, made as it first draws (`make` runs inside `collect`, so its effects are ended with
 * it) and ended when it goes. `key` names it among drawings React starts again: the same screen of the same thing.
 * One made for a drawing that never reaches the screen is ended a moment later.
 */
/**
 * Options for React's createRoot: an error React meets while drawing, with the components it was drawing, handed to
 * Sluurp's development overlay (which then names the app's own component, even for a library's error); the console
 * otherwise.
 *
 *     createRoot(element, reportErrors)
 */
export const reportErrors = {
  onUncaughtError: (error: unknown, info: { componentStack?: string }) => tell(error, info),
  onCaughtError: (error: unknown, info: { componentStack?: string }) => tell(error, info),
};
function tell(error: unknown, info: { componentStack?: string }) {
  const report = (globalThis as { __sluurpReport?: (e: unknown, stack?: string) => void }).__sluurpReport;
  if (report) report(error, info.componentStack);
  else console.error(error);
}

export function useModel<T>(key: string, make: () => T): T {
  const [held] = useState(() => {
    const kept = pending.get(key);
    if (kept) {
      clearTimeout(kept.timer);
      pending.delete(key);
    }
    const made = kept ?? (() => {
      const [model, end] = collect(make);
      return { model, end, timer: 0 as unknown as ReturnType<typeof setTimeout> };
    })();
    made.timer = setTimeout(() => pending.get(key) === made && (pending.delete(key), made.end()), 1000);
    pending.set(key, made);
    return made;
  });
  useEffect(() => {
    // On screen: no longer for another drawing to take.
    clearTimeout(held.timer);
    if (pending.get(key) === held) pending.delete(key);
    return () => held.end();
  }, []);
  return held.model as T;
}

export function useSignal<T>(source: () => T): [T, (value: T | ((now: T) => T)) => void];
export function useSignal<T>(start: T): [T, (value: T | ((now: T) => T)) => void];
export function useSignal<T>(source: Signal<T> | T): [T, (value: T | ((now: T) => T)) => void] {
  // A function is read; anything else is the start of a signal of the component's own.
  // Made when first needed, not only on the first render: a hot update keeps this hook's state while the code that
  // calls it may now give a value where it gave a signal.
  const mine = useRef<Signal<T> | null>(null);
  if (typeof source !== "function" && !mine.current) mine.current = signal(source) as Signal<T>;
  const own = typeof source === "function" ? null : mine.current;
  const read = (own ?? source) as Signal<T>;
  const read$ = useRef(read);
  const value = useRef<T>(undefined as T);
  const started = useRef(false);
  // Another source (a face for another person): its value now, and the signals it reads tracked once committed.
  const retrack = useRef<Signal<number> | null>(null);
  retrack.current ??= signal(0) as Signal<number>;
  const moved = started.current && read$.current !== read;
  read$.current = read;
  if (moved) value.current = untrack(read);
  const quiet = useRef(false);
  useEffect(() => {
    if (!moved) return;
    quiet.current = true;
    retrack.current!.set!(untrack(retrack.current!) + 1);
  });
  if (!started.current) {
    if (own) value.current = untrack(() => read$.current());
    else {
      const first = readCount(() => read$.current());
      // A function that reads no signal never changes: most likely a start value given as a function.
      if (!first.count) throw misuse("useSignal: this function reads no signal, so it would never change. A start value is given as a value: useSignal(start()), not useSignal(start).", useSignal);
      value.current = first.value;
    }
    started.current = true;
  }
  // Run again by a change of what it read, or quietly by a new source: its value was taken while rendering.
  const subscribe = useCallback((changed: () => void) => effect(() => {
    retrack.current!();
    const next = read$.current();
    if (quiet.current) {
      quiet.current = false;
      return;
    }
    value.current = next;
    changed();
  }), []);
  const now = useSyncExternalStore(subscribe, () => value.current, () => value.current);
  const set = useCallback((next: T | ((now: T) => T)) => {
    const target = read$.current;
    if (!target.set) throw new Error("useSignal: this one is computed, it has no set");
    // A function is worked out from the value now, as useState's set does; a function to keep goes in wrapped.
    target.set(typeof next === "function" ? (next as (now: T) => T)(untrack(target)) : next);
  }, []);
  return [now, set];
}

type Row = { id: string } & Record<string, any>;
type LiveOptions = { filter?: string; sort?: string; keep?: boolean; expand?: string | Record<string, unknown>; limit?: number };

const collectionOf = (name: string, client?: Sluurp) => (client ?? (shared ??= new Sluurp())).collection(name);
let shared: Sluurp | undefined;

/**
 * A collection's rows, kept current as they are added, changed and removed (here or anywhere), from the rows this
 * browser holds first. `ready` once the server's answer is in; `loadMore` asks for the next ones past `limit`.
 */
export function useLive<T extends Row = Row>(collection: string, options: LiveOptions = {}, client?: Sluurp) {
  const key = JSON.stringify(options);
  const query = useMemo(() => live<T>(collectionOf(collection, client) as never, options), [collection, key, client]);
  const [rows] = useSignal(query);
  const [ready] = useSignal(() => query.ready());
  const [error] = useSignal(() => query.error());
  const [hasMore] = useSignal(() => query.hasMore());
  return { rows, ready, error, hasMore, loadMore: query.loadMore };
}

/** One row, kept current; `undefined` until it is known, and when there is none (then `ready` says which). */
export function useRow<T extends Row = Row>(collection: string, id: string, client?: Sluurp) {
  const read = useMemo(() => liveRow<T>(collectionOf(collection, client) as never, id), [collection, id, client]);
  const [row] = useSignal(read);
  const [ready] = useSignal(() => read.ready());
  return { row, ready };
}
