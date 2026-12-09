import { createCipheriv, randomBytes } from "node:crypto";
import { Buffer } from "node:buffer";
import { describe, expect, it, vi } from "vitest";
import { openAgentShare, type AgentShareSnapshot } from "@getpaseo/protocol/agent-share";

// Metro uses this package rather than Node's built-in Buffer implementation.
vi.mock("buffer", async () => await import("buffer/"));

// Exercise the native API boundary with real AES-GCM to verify browser compatibility.
vi.mock("expo-crypto", () => ({
  AESKeySize: { AES256: 256 },
  AESEncryptionKey: {
    generate: async (size: number) => {
      expect(size).toBe(256);
      const bytes = randomBytes(32);
      return { bytes: async () => bytes };
    },
  },
  aesEncryptAsync: async (
    plaintext: string,
    key: { bytes(): Promise<Uint8Array> },
    options: { nonce: { length: number }; tagLength: number },
  ) => {
    expect(options).toEqual({ nonce: { length: 12 }, tagLength: 16 });
    expect(typeof plaintext).toBe("string");
    expect(plaintext).toMatch(/^[A-Za-z0-9+/]+={0,2}$/);
    const bytes = Buffer.from(plaintext, "base64");
    const iv = randomBytes(options.nonce.length);
    const cipher = createCipheriv("aes-256-gcm", await key.bytes(), iv);
    const ciphertext = Buffer.concat([cipher.update(bytes), cipher.final(), cipher.getAuthTag()]);
    return {
      iv: async () => iv,
      ciphertext: async (config: { includeTag: boolean }) => {
        expect(config.includeTag).toBe(true);
        return ciphertext;
      },
    };
  },
}));

import { sealAgentShare } from "./seal.native";

const snapshot: AgentShareSnapshot = {
  version: 1,
  title: "Android 分享 · 🔗",
  sharedAt: "2026-12-09T02:00:00.000Z",
  entries: [],
};

describe("native share interoperability", () => {
  it("creates a fragment-safe envelope that the existing browser viewer decrypts", async () => {
    const sealed = await sealAgentShare(snapshot);
    expect(sealed.key).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(sealed.envelope.iv).toMatch(/^[A-Za-z0-9_-]{16}$/);
    expect(await openAgentShare(sealed.envelope, sealed.key)).toEqual(snapshot);
    const second = await sealAgentShare(snapshot);
    expect(second.key).not.toBe(sealed.key);
    expect(second.envelope.iv).not.toBe(sealed.envelope.iv);
  });

  it("rejects tampered ciphertext in the browser viewer", async () => {
    const sealed = await sealAgentShare(snapshot);
    const bytes = Buffer.from(sealed.envelope.ciphertext, "base64url");
    bytes[0] ^= 1;
    await expect(
      openAgentShare({ ...sealed.envelope, ciphertext: bytes.toString("base64url") }, sealed.key),
    ).rejects.toThrow();
  });
});
