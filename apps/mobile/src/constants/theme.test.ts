import { expect, test } from 'bun:test';
import { Glob } from 'bun';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const source = join(import.meta.dir, '..');
const screens = [...new Glob('{app,components}/**/*.tsx').scanSync(source)];
const theme = readFileSync(join(source, 'constants/theme.ts'), 'utf8');
const desktop = readFileSync(join(source, '../../../src/theme.rs'), 'utf8');

// Text and corners come from the theme, so every screen keeps the desktop's few
// sizes. Sizes worked out from a prop, such as initials in an avatar, are fine.
test('screens take text sizes and corners from the theme', () => {
  expect(screens.length).toBeGreaterThan(80);
  const literal = screens.flatMap(file => readFileSync(join(source, file), 'utf8').split('\n')
    .flatMap((line, index) => /\b(fontSize|border\w*Radius):\s*[\d.]+/.test(line) && !/:\s*0\b/.test(line) ? [`${file}:${index + 1} ${line.trim()}`] : []));
  expect(literal).toEqual([]);
});

test('the phone uses the desktop names and corners', () => {
  const block = (text: string, start: string) => { const at = text.indexOf(start); return text.slice(at, text.indexOf('\n}', at)); };
  const names = [...block(desktop, 'pub mod type_size').matchAll(/pub const (\w+): f32/g)].map(match => match[1]!.toLowerCase());
  for (const name of names) expect(theme).toContain(`  ${name}: { fontSize:`);
  const corners = [...block(desktop, 'pub mod radius').matchAll(/pub const (\w+): Pixels = px\((\d+)/g)];
  expect(corners).toHaveLength(5);
  for (const [, name, size] of corners) expect(theme).toContain(`  ${name!.toLowerCase()}: ${size},`);
});
