import * as React from "react"

type Load<T> = { data: T | undefined; error: unknown; loading: boolean; set: (data: T) => void; reload: () => void }

/**
 * What an async function answers, asked again when `deps` change: `loading` until the first answer, the last answer
 * kept while a newer one is on its way, `error` when it failed. `set` puts an answer in by hand (one a save gave).
 */
function useLoad<T>(load: () => Promise<T>, deps: React.DependencyList = []): Load<T> {
  const [state, setState] = React.useState<{ data: T | undefined; error: unknown; loading: boolean }>({ data: undefined, error: null, loading: true })
  const [round, setRound] = React.useState(0)
  React.useEffect(() => {
    let live = true
    setState((s) => ({ ...s, loading: true }))
    load().then(
      (data) => live && setState({ data, error: null, loading: false }),
      (error) => live && setState((s) => ({ ...s, error, loading: false })),
    )
    return () => {
      live = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, round])
  return {
    ...state,
    set: (data) => setState({ data, error: null, loading: false }),
    reload: () => setRound((n) => n + 1),
  }
}

export { useLoad }
