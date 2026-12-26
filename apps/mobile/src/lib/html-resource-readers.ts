import {
  readHtmlResourceSet,
  type ArtifactLibraryItem,
  type HtmlSourceQuery,
  type WakuClient,
} from "@waku/client";
import { validateArtifactItem } from "./artifact-library";
const shape = (v: unknown, fields: string): v is Record<string, any> =>
  !!v &&
  typeof v === "object" &&
  !Array.isArray(v) &&
  Object.keys(v).sort().join(",") === fields.split(",").sort().join(",");
const same = (a: object, b: Record<string, unknown>) =>
  Object.keys(a).every((k) => (a as Record<string, unknown>)[k] === b[k]);
export async function readArtifactHtmlResources(
  client: Pick<WakuClient, "request">,
  expected: ArtifactLibraryItem,
  original: Uint8Array,
  current: () => boolean,
  digest: (bytes: Uint8Array) => Promise<string>,
) {
  validateArtifactItem(expected);
  if (expected.format !== "html") return null;
  const read = async (source?: HtmlSourceQuery) => {
    if (!current()) throw new Error("HTML resource read scope changed");
    const reply = await client.request(
      source
        ? { type: "readArtifactHtmlSource", query: { expected, source } }
        : { type: "readArtifactHtmlManifest", query: { expected } },
      undefined,
      undefined,
      { timeoutMs: 30_000 },
    );
    if (!current()) throw new Error("HTML resource read scope changed");
    if (
      (reply.type !== "artifactHtmlManifest" &&
        reply.type !== "artifactHtmlSource") ||
      reply.type !== (source ? "artifactHtmlSource" : "artifactHtmlManifest") ||
      !shape(reply.result, source ? "document,chunk" : "document,manifest")
    )
      throw new Error("Invalid HTML resource response");
    validateArtifactItem(reply.result.document);
    if (!same(expected, reply.result.document))
      throw new Error("HTML resource publication changed");
    return source
      ? (reply.result as any).chunk
      : (reply.result as any).manifest;
  };
  return readHtmlResourceSet(expected, original, {
    manifest: () => read(),
    chunk: (q) => read(q),
    digest,
    current,
  });
}
