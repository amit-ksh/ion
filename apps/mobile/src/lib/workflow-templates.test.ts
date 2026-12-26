import { expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { WORKFLOW_TEMPLATES } from './workflow-templates';

test('the phone offers exactly the loops the computer can open', () => {
  const folder = join(import.meta.dir, '../../../../crates/waku-protocol/src/workflow_files');
  const shipped = readdirSync(folder).filter(file => file.endsWith('.json'))
    .map(file => JSON.parse(readFileSync(join(folder, file), 'utf8')) as { name: string; about: string })
    .map(({ name, about }) => ({ name, about }));
  const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name);
  expect([...WORKFLOW_TEMPLATES].sort(byName)).toEqual(shipped.sort(byName));
});
