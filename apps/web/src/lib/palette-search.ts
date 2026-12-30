export { fuzzyScore } from '@ion/client/fuzzy-search'

export function shouldKeepPreviousPaletteItems(
  nextCount: number,
  searchPending: boolean,
  previousCount: number,
): boolean {
  return nextCount === 0 && searchPending && previousCount > 0
}
