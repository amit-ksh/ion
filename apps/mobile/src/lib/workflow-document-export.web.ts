import { documentFileName, documentMime, type ExportedDocument } from "./document-file";
export async function exportWorkflowDocument(
  record: ExportedDocument,
  bytes: Uint8Array,
  current: () => boolean,
): Promise<void> {
  if (!current()) throw new Error("Document export scope changed");
  const mime = documentMime(record.format);
  const url = URL.createObjectURL(
    new Blob([bytes.slice().buffer], { type: mime }),
  );
  try {
    if (!current()) throw new Error("Document export scope changed");
    const link = document.createElement("a");
    link.href = url;
    link.download = documentFileName(record, Date.now().toString());
    document.body.appendChild(link);
    link.click();
    link.remove();
  } finally {
    setTimeout(() => URL.revokeObjectURL(url), 1_000);
  }
}
