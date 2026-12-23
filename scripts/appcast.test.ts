import { expect, test } from "bun:test";
import { generateKeyPairSync } from "node:crypto";

import { downloadUrlPrefix, releasesUrl } from "./appcast.ts";
import { appPublicKey, parseAppcast, privateKeyFromSparkleSecret, publicKeyBase64, renderAppcast } from "./appcast-windows.ts";

test("updates come from this project and never from the one it was forked from", async () => {
  expect(releasesUrl).toBe("https://github.com/amit-ksh/ion/releases");
  expect(downloadUrlPrefix("1.2.3")).toBe("https://github.com/amit-ksh/ion/releases/download/v1.2.3/");
  // The original project's key. Trusting it would let its installer replace Ion.
  expect(await appPublicKey()).not.toBe("gv9GLMPjH5yMQkZMFXnoNfHOyL8/7KGzl/jzAqlzZZY=");
  expect(Buffer.from(await appPublicKey(), "base64")).toHaveLength(32);
});

test("a stored signing key gives back its own public key", () => {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const seed = Buffer.from(privateKey.export({ format: "jwk" }).d!, "base64url");
  const expected = Buffer.from(publicKey.export({ format: "jwk" }).x!, "base64url");
  const secret = Buffer.concat([seed, expected]).toString("base64");
  expect(publicKeyBase64(privateKeyFromSparkleSecret(secret))).toBe(expected.toString("base64"));
});

test("a feed keeps what the updater needs", () => {
  const item = { version: "1.2.3", url: `${downloadUrlPrefix("1.2.3")}ion-1.2.3-x86_64-Setup.exe`, length: 7, signature: "c2ln", pubDate: "now" };
  expect(parseAppcast(renderAppcast("x86_64", [item]))).toEqual([item]);
});
