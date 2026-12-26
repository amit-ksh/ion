import { documentTextSteps } from "./document-text";

export type ExportedDocument = { id: string; name: string; format: string };

/** Native UTF-8 decoding without a required TextDecoder/Buffer polyfill. */
export function decodeDocumentText(bytes: Uint8Array): string {
  const steps = documentTextSteps(bytes);
  for (;;) {
    const step = steps.next();
    if (step.done) return step.value;
  }
}
export function documentFileName(
  document: ExportedDocument,
  suffix: string,
): string {
  const format = /^[a-z0-9]{1,12}$/.test(document.format.toLowerCase())
    ? document.format.toLowerCase()
    : "bin";
  const stem =
    document.name
      .replace(/[^a-zA-Z0-9 _.-]/g, "_")
      .replace(/^[. ]+|[. ]+$/g, "")
      .slice(0, 60) || "document";
  return `${stem}-${document.id.slice(0, 8)}-${suffix.replace(/[^a-zA-Z0-9]/g, "").slice(0, 32)}.${format}`;
}

export function documentMime(format: string): string {
  if (["html", "htm"].includes(format)) return "text/html";
  return (
    {
      pdf: "application/pdf",
      docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
      json: "application/json",
      xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
      pptx: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
      png: "image/png",
      svg: "image/svg+xml",
      xml: "application/xml",
      yaml: "application/yaml",
      yml: "application/yaml",
      csv: "text/csv",
    }[format] ?? "text/plain"
  );
}
