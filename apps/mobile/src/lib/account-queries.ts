import type { QueryClient, QueryKey } from '@tanstack/react-query';
import type { CloudAccountActions } from './cloud-account.types';

// Everything else on the phone comes from a paired computer and stays usable
// without an Ion account, so only these queries follow the signed-in account.
const ACCOUNT_QUERIES = new Set(['managed-apps']);

export function isAccountQuery(key: QueryKey): boolean {
  return key.some((part) =>
    Array.isArray(part) ? isAccountQuery(part) : typeof part === 'string' && ACCOUNT_QUERIES.has(part));
}

/** Drops the previous account's data and refetches any screen showing it. */
export async function resetAccountQueries(client: QueryClient): Promise<void> {
  const owned = { predicate: ({ queryKey }: { queryKey: QueryKey }) => isAccountQuery(queryKey) };
  await client.cancelQueries(owned);
  await client.resetQueries(owned);
}

/** Token refreshes also notify listeners, so compare the account itself. */
export function watchAccountQueries(
  account: Pick<CloudAccountActions, 'status' | 'subscribe' | 'onSignOut'>,
  client: QueryClient,
): () => void {
  let current: string | undefined;
  let run = 0;
  const check = async (initial = false) => {
    const own = ++run;
    const next = await account.status().catch(() => null);
    // A locked vault says nothing about whether the account changed.
    if (own !== run || !next || next.problem || next.workspaceId === current) return;
    current = next.workspaceId;
    if (!initial) await resetAccountQueries(client);
  };
  void check(true);
  const changed = account.subscribe(() => void check());
  const signedOut = account.onSignOut(() => {
    run++;
    current = undefined;
    void resetAccountQueries(client);
  });
  return () => {
    run++;
    changed();
    signedOut();
  };
}
