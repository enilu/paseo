import { Buffer } from "buffer";
import { AESEncryptionKey, AESKeySize, aesEncryptAsync } from "expo-crypto";
import {
  AgentShareSnapshotSchema,
  type AgentShareSnapshot,
  type SealedAgentShare,
} from "@getpaseo/protocol/agent-share";

function encodeBase64Url(bytes: Uint8Array): string {
  return Buffer.from(bytes)
    .toString("base64")
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replace(/=+$/, "");
}

export async function sealAgentShare(snapshot: AgentShareSnapshot): Promise<SealedAgentShare> {
  const validated = AgentShareSnapshotSchema.parse(snapshot);
  const key = await AESEncryptionKey.generate(AESKeySize.AES256);
  // Use Expo's explicit base64 input format across the native bridge. A JS Buffer subclass
  // is not reliably converted to Android's Either<ByteArray, String> argument.
  const plaintext = Buffer.from(JSON.stringify(validated), "utf8").toString("base64");
  const sealed = await aesEncryptAsync(plaintext, key, {
    nonce: { length: 12 },
    tagLength: 16,
  });
  // WebCrypto's AES-GCM format appends the authentication tag to the ciphertext.
  // Keep the existing share envelope so native links open in the same browser viewer.
  const [keyBytes, iv, ciphertext] = await Promise.all([
    key.bytes(),
    sealed.iv(),
    sealed.ciphertext({ includeTag: true }),
  ]);
  return {
    envelope: {
      version: 1,
      iv: encodeBase64Url(iv),
      ciphertext: encodeBase64Url(ciphertext),
    },
    key: encodeBase64Url(keyBytes),
  };
}
