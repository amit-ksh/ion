import { describe, expect, test } from 'bun:test'
import {
  formatDocumentTitle,
  ION_DOCUMENT_TITLE,
} from './use-document-title'

describe('formatDocumentTitle', () => {
  test('uses the product title without a section', () => {
    expect(formatDocumentTitle()).toBe(ION_DOCUMENT_TITLE)
    expect(formatDocumentTitle('   ')).toBe(ION_DOCUMENT_TITLE)
  })

  test('identifies the current browser surface', () => {
    expect(formatDocumentTitle('New Task')).toBe('New Task — ion Web')
    expect(formatDocumentTitle('  General  ')).toBe('General — ion Web')
  })

  test('does not duplicate the product title', () => {
    expect(formatDocumentTitle(ION_DOCUMENT_TITLE)).toBe(ION_DOCUMENT_TITLE)
  })
})
