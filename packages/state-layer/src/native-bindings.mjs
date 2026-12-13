// Optional local host storage. The replay key stays outside both files.
import { createCipheriv, createDecipheriv, hkdfSync, randomBytes } from "node:crypto";

function derive(key, digest) {
  return hkdfSync("sha256", key, digest, "browser-state/native-inputs/v1", 32);
}

export function sealBindings(key, digest, values) {
  const nonce = randomBytes(12);
  const cipher = createCipheriv("aes-256-gcm", derive(key, digest), nonce);
  const body = cipher.update(JSON.stringify([...values]), "utf8");
  return Buffer.concat([nonce, body, cipher.final(), cipher.getAuthTag()]);
}

export function openBindings(key, digest, bytes) {
  try {
    const cipher = createDecipheriv("aes-256-gcm", derive(key, digest), bytes.subarray(0, 12));
    cipher.setAuthTag(bytes.subarray(-16));
    const body = Buffer.concat([cipher.update(bytes.subarray(12, -16)), cipher.final()]);
    return JSON.parse(body.toString("utf8"));
  } catch {
    throw new Error("invalid input vault or trace binding");
  }
}
