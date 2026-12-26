import { expect, test } from 'bun:test';
import type { WakuClient } from '@waku/client';
import { assetPicture, drawingRatio, filterMedia, hasPicture, loadMedia } from './project-assets';

const file = (path: string, modifiedAt: number, kind = 'image', bytes = 100) => ({ path, kind, bytes, modifiedAt });
const client = (answers: Record<string, unknown>) => ({
  request: async (command: { projectId: string }) => {
    const answer = answers[command.projectId];
    if (!answer) throw new Error('missing folder');
    return answer;
  },
}) as unknown as WakuClient;

test('media from every project is listed newest first, and a missing folder hides only itself', async () => {
  const projects = [{ id: 'a', name: 'Trail' }, { id: 'gone', name: 'Gone' }, { id: 'b', name: 'Site' }];
  const { assets, more } = await loadMedia(client({
    a: { type: 'projectAssets', assets: [file('design/hero.png', 10)], more: false },
    b: { type: 'projectAssets', assets: [file('out/launch.mp4', 20, 'video')], more: true },
  }), projects);
  expect(assets.map(asset => [asset.name, asset.projectName])).toEqual([['launch.mp4', 'Site'], ['hero.png', 'Trail']]);
  expect(more).toBe(true);
  expect(filterMedia(assets, { kind: 'video', project: null, search: '' })).toHaveLength(1);
  expect(filterMedia(assets, { kind: null, project: 'a', search: ' HERO ' })).toHaveLength(1);
  expect(filterMedia(assets, { kind: 'video', project: 'a', search: '' })).toHaveLength(0);
});

test('no readable folder is an error, and no projects is simply empty', async () => {
  await expect(loadMedia(client({}), [{ id: 'gone', name: 'Gone' }])).rejects.toThrow('Could not read');
  expect((await loadMedia(client({}), [])).assets).toEqual([]);
});

test('large pictures wait until they are opened, and other media has none', () => {
  const large = { path: 'a.png', kind: 'image' as const, bytes: 5 * 1024 * 1024 };
  expect(hasPicture(large, 'thumbnail')).toBe(false);
  expect(hasPicture(large, 'full')).toBe(true);
  expect(hasPicture({ path: 'a.mp4', kind: 'video', bytes: 10 }, 'full')).toBe(false);
  expect(hasPicture({ path: 'a.svg', kind: 'image', bytes: 1024 * 1024 }, 'full')).toBe(false);
});

test('drawings keep their text and may not pull in other content', () => {
  const svg = (inner: string) => btoa(String.fromCharCode(...new TextEncoder().encode(`<svg>${inner}</svg>`)));
  expect(assetPicture('a.svg', svg('<text>é</text>'))).toEqual({ type: 'vector', xml: '<svg><text>é</text></svg>' });
  expect(() => assetPicture('a.svg', svg('<image href="https://example.com/a.png"/>'))).toThrow();
  expect(assetPicture('b.PNG', 'AAAA')).toEqual({ type: 'bitmap', uri: 'data:image/png;base64,AAAA' });
});

test('a drawing keeps its own shape', () => {
  expect(drawingRatio('<svg xmlns="x" viewBox="0 0 400 200"><path/></svg>')).toBe(2);
  expect(drawingRatio('<svg width="30px" height="60" stroke-width="9">')).toBe(0.5);
  expect(drawingRatio('<svg>')).toBe(1);
});
