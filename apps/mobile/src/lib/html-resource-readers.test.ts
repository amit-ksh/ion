import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { createHash, randomUUID } from "node:crypto";
import type { WakuClient } from "@waku/client";
import { readArtifactHtmlResources } from "./html-resource-readers";
const file = process.env.ION_HTML_RESOURCES_FIXTURE;
const check = test.skipIf(!file);
const digest = async (b: Uint8Array) =>
  createHash("sha256").update(b).digest("hex");
function fixture() {
  const f = JSON.parse(readFileSync(file!, "utf8")),
    original = Buffer.from(f.original, "base64");
  const nativeChunk = (q: any) =>
    f.chunks.find(
      (c: any) => c.sourceIndex === q.sourceIndex && c.offset === q.offset,
    );
  const client = {
    request: async (q: any) =>
      q.type === "readArtifactHtmlManifest"
        ? {
            type: "artifactHtmlManifest",
            result: { document: f.expected, manifest: f.manifest },
          }
        : {
            type: "artifactHtmlSource",
            result: {
              document: f.expected,
              chunk: nativeChunk(q.query.source),
            },
          },
  } as unknown as Pick<WakuClient, "request">;
  return { f, original, client };
}
check(
  "direct phone source reader consumes actual native RPC data with its original commitment",
  async () => {
    const { f, original, client } = fixture();
    const result = await readArtifactHtmlResources(
      client,
      f.expected,
      original,
      () => true,
      digest,
    );
    expect(result?.sources.length).toBe(5);
    expect(result?.manifest.entryPath).toBe("経緯🚀.html");
    expect(result?.sources[2]!.length).toBeGreaterThan(50000);
  },
);
check(
  "direct source reading refuses changed selection and owner generations",
  async () => {
    const { f, original, client } = fixture();
    const bad = {
      request: async (q: any) => {
        const result: any = await client.request(q);
        return {
          ...result,
          result: {
            ...result.result,
            document: { ...result.result.document, taskId: randomUUID() },
          },
        };
      },
    } as unknown as Pick<WakuClient, "request">;
    await expect(
      readArtifactHtmlResources(bad, f.expected, original, () => true, digest),
    ).rejects.toThrow("publication changed");
    let live = true;
    const changed = {
      request: async (q: any) => {
        const result = await client.request(q);
        live = false;
        return result;
      },
    } as unknown as Pick<WakuClient, "request">;
    await expect(
      readArtifactHtmlResources(
        changed,
        f.expected,
        original,
        () => live,
        digest,
      ),
    ).rejects.toThrow("scope changed");
  },
);
