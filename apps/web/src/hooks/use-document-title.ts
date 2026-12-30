import { useEffect } from 'react'

export const ION_DOCUMENT_TITLE = 'ion Web'

export function formatDocumentTitle(section?: string | null): string {
  const normalized = section?.trim()
  if (!normalized || normalized === ION_DOCUMENT_TITLE) return ION_DOCUMENT_TITLE
  return `${normalized} — ${ION_DOCUMENT_TITLE}`
}

export function useDocumentTitle(section?: string | null) {
  const title = formatDocumentTitle(section)
  useEffect(() => {
    document.title = title
  }, [title])
}
