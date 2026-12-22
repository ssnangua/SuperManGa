/**
 * Serialize writers of the shared `reader.json` store within this process.
 * Cross-process safety is the backend lock around each read-merge-write.
 */

let chain: Promise<void> = Promise.resolve();

/** Run `fn` after prior store writers in this process finish. */
export function withStoreWriteLock<T>(fn: () => Promise<T>): Promise<T> {
  const run = chain.catch(() => {}).then(fn);
  chain = run.then(
    () => undefined,
    () => undefined,
  );
  return run;
}
