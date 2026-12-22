import { expect, test } from 'bun:test';
import { QueryClient } from '@tanstack/react-query';
import { isAccountQuery, resetAccountQueries, watchAccountQueries } from './account-queries';

test('only account data is recognized, wherever its key is nested', () => {
  expect(isAccountQuery(['daemon', 'pc', 'automations', 'ws://pc', 1, 'managed-apps', ''])).toBe(true);
  expect(isAccountQuery(['daemon', 'pc', ['managed-apps', 'git']])).toBe(true);
  expect(isAccountQuery(['daemon', 'pc', 'session', 'managed-apps-notes'])).toBe(false);
});

test('changing account clears its data and keeps the paired computer', async () => {
  const client = new QueryClient();
  const tasks = ['daemon', 'pc', 'session'];
  const apps = ['daemon', 'pc', 'automations', 'managed-apps'];
  client.setQueryData(tasks, 'local task');
  client.setQueryData(apps, 'previous account');
  await resetAccountQueries(client);
  expect(client.getQueryData<string>(tasks)).toBe('local task');
  expect(client.getQueryData(apps)).toBeUndefined();
});

test('a token refresh keeps account data; another account or sign-out clears it', async () => {
  const client = new QueryClient();
  const apps = ['managed-apps'];
  let workspaceId: string | undefined = 'one';
  let changed = () => {};
  let signedOut = () => {};
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  const stop = watchAccountQueries({
    status: async () => ({ available: true, signedIn: !!workspaceId, workspaceId }),
    subscribe: (listener) => { changed = listener; return () => {}; },
    onSignOut: (listener) => { signedOut = listener; return () => {}; },
  }, client);
  await settle();
  client.setQueryData(apps, 'one');
  changed();
  await settle();
  expect(client.getQueryData<string>(apps)).toBe('one');
  workspaceId = 'two';
  changed();
  await settle();
  expect(client.getQueryData(apps)).toBeUndefined();
  client.setQueryData(apps, 'two');
  signedOut();
  await settle();
  expect(client.getQueryData(apps)).toBeUndefined();
  stop();
});
