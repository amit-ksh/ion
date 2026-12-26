/** Strict base64 without Buffer or atob, for every client. */
export function base64Bytes(
  value: string,
  maxBytes = 16_384,
): Uint8Array {
  if (
    !Number.isSafeInteger(maxBytes) ||
    maxBytes < 1 ||
    maxBytes > 32_768 ||
    value.length > Math.ceil(maxBytes / 3) * 4 ||
    value.length % 4 !== 0 ||
    !/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(
      value,
    )
  )
    throw new Error("Invalid document chunk encoding");
  const alphabet =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const padding = value.endsWith("==") ? 2 : value.endsWith("=") ? 1 : 0;
  const count = (value.length / 4) * 3 - padding;
  if (count > maxBytes)
    throw new Error("Document chunk exceeds its byte bound.");
  const bytes = new Uint8Array(count);
  let out = 0;
  for (let i = 0; i < value.length; i += 4) {
    const a = alphabet.indexOf(value[i]!),
      b = alphabet.indexOf(value[i + 1]!),
      c = value[i + 2] === "=" ? 0 : alphabet.indexOf(value[i + 2]!),
      d = value[i + 3] === "=" ? 0 : alphabet.indexOf(value[i + 3]!);
    if (
      i + 4 === value.length &&
      ((padding === 2 && (b & 15) !== 0) || (padding === 1 && (c & 3) !== 0))
    )
      throw new Error("Noncanonical document chunk");
    const word = (a << 18) | (b << 12) | (c << 6) | d;
    if (out < bytes.length) bytes[out++] = word >> 16;
    if (out < bytes.length) bytes[out++] = word >> 8;
    if (out < bytes.length) bytes[out++] = word;
  }
  return bytes;
}
