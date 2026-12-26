import type { AssetKind, Project, ProjectAsset, WakuClient } from '@waku/client';
import { queryOptions } from '@tanstack/react-query';

/** One media file in a project's folder on the paired computer. */
export interface MediaAsset extends ProjectAsset {
  id: string;
  name: string;
  projectId: string;
  projectName: string;
}

export const ASSET_KINDS: { id: AssetKind; name: string }[] = [
  { id: 'image', name: 'Images' },
  { id: 'video', name: 'Video' },
  { id: 'audio', name: 'Audio' },
  { id: 'model', name: '3D' },
  { id: 'page', name: 'Pages' },
];

/** A grid scrolls past many files; larger pictures load when they are opened. */
const MAX_THUMBNAIL_BYTES = 3 * 1024 * 1024;
/** The daemon's own limit for one file. */
const MAX_PREVIEW_BYTES = 32 * 1024 * 1024;
const MAX_SVG_BYTES = 512 * 1024;
const MIME: Record<string, string> = {
  png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp', gif: 'image/gif', bmp: 'image/bmp',
};

export function assetExtension(path: string): string {
  return path.slice(path.lastIndexOf('.') + 1).toLowerCase();
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10_240 ? 1 : 0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** Every project's media, newest first. A project whose folder is gone adds
 * nothing instead of hiding the others. */
export async function loadMedia(client: WakuClient, projects: readonly Pick<Project, 'id' | 'name'>[]): Promise<{ assets: MediaAsset[]; more: boolean }> {
  const pages = await Promise.all(projects.map(project =>
    client.request({ type: 'listProjectAssets', projectId: project.id })
      .then(response => response.type === 'projectAssets' ? { project, response } : null)
      .catch(() => null)));
  const found = pages.filter(page => page !== null);
  if (projects.length && !found.length) throw new Error('Could not read the project folders. Refresh to retry.');
  return {
    assets: found.flatMap(({ project, response }) => response.assets.map(asset => ({
      ...asset,
      id: `${project.id}:${asset.modifiedAt}:${asset.path}`,
      name: asset.path.slice(asset.path.lastIndexOf('/') + 1),
      projectId: project.id,
      projectName: project.name,
    }))).sort((a, b) => b.modifiedAt - a.modifiedAt),
    more: found.some(({ response }) => response.more),
  };
}

export function filterMedia(assets: readonly MediaAsset[], filter: { kind: string | null; project: string | null; search: string }): MediaAsset[] {
  const search = filter.search.trim().toLocaleLowerCase();
  return assets.filter(asset => (!filter.kind || asset.kind === filter.kind)
    && (!filter.project || asset.projectId === filter.project)
    && (!search || asset.path.toLocaleLowerCase().includes(search)));
}

/** Whether this phone can draw the file, as a grid thumbnail or opened. */
export function hasPicture(asset: Pick<ProjectAsset, 'path' | 'kind' | 'bytes'>, size: 'thumbnail' | 'full'): boolean {
  if (asset.kind !== 'image' || asset.bytes < 1) return false;
  const extension = assetExtension(asset.path);
  if (extension === 'svg') return asset.bytes <= MAX_SVG_BYTES;
  return extension in MIME && asset.bytes <= (size === 'thumbnail' ? MAX_THUMBNAIL_BYTES : MAX_PREVIEW_BYTES);
}

export type AssetPicture = { type: 'bitmap'; uri: string } | { type: 'vector'; xml: string };

export function assetPicture(path: string, base64: string): AssetPicture {
  const extension = assetExtension(path);
  if (extension !== 'svg') return { type: 'bitmap', uri: `data:${MIME[extension]};base64,${base64}` };
  const binary = atob(base64);
  let escaped = '';
  for (let index = 0; index < binary.length; index++) escaped += `%${binary.charCodeAt(index).toString(16).padStart(2, '0')}`;
  const xml = decodeURIComponent(escaped);
  // An embedded picture could be a link that this phone would then fetch.
  if (/<image\b|<foreignObject\b/i.test(xml)) throw new Error('This drawing embeds other content.');
  return { type: 'vector', xml };
}

export function assetPictureQuery(client: WakuClient | null, profileId: string | undefined, asset: Pick<MediaAsset, 'id' | 'path' | 'projectId'>, enabled: boolean) {
  return queryOptions({
    queryKey: ['daemon', profileId ?? 'disconnected', 'asset-picture', asset.id] as const,
    queryFn: async () => {
      if (!client) throw new Error('Your computer is disconnected.');
      const response = await client.request({ type: 'readProjectAsset', projectId: asset.projectId, path: asset.path });
      if (response.type !== 'blobData') throw new Error('Could not read this file.');
      return assetPicture(asset.path, response.bytes);
    },
    enabled: enabled && Boolean(client),
    // The id changes with the file, so a picture never goes stale; it is let go
    // soon after it leaves the screen to keep memory small.
    staleTime: Infinity,
    gcTime: 60_000,
    retry: false,
  });
}

/** Width over height of a drawing, from its view box or its size. */
export function drawingRatio(xml: string): number {
  const tag = /<svg\b[^>]*>/i.exec(xml)?.[0] ?? '';
  const box = /\bviewBox\s*=\s*["']([^"']+)["']/i.exec(tag)?.[1]?.trim().split(/[\s,]+/).map(Number);
  const side = (name: string) => Number.parseFloat(new RegExp(`\\s${name}\\s*=\\s*["']([\\d.]+)`, 'i').exec(tag)?.[1] ?? '');
  const ratio = box?.length === 4 ? box[2]! / box[3]! : side('width') / side('height');
  return Number.isFinite(ratio) && ratio > 0 ? ratio : 1;
}
