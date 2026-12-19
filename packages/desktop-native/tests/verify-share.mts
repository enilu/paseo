/** Cross-language compatibility: decrypt Rust's outgoing share with the actual browser implementation. */
import { readFile } from "node:fs/promises";
import assert from "node:assert/strict";
import { openAgentShare } from "../../protocol/src/agent-share.js";

const file = process.argv[2];
if (!file) throw new Error("Usage: tsx verify-share.mts <probe-share-output.json>");
const created = JSON.parse(await readFile(file, "utf8"));
const url = new URL(created.url);
const id = url.pathname.split("/").at(-1);
const response = await fetch(`${url.origin}/api/shares/${id}`);
assert.equal(response.status, 200);
const raw = await response.text();
assert(!raw.includes("echo hello"));
assert(!raw.includes(url.hash.slice(1)));
const snapshot = await openAgentShare(JSON.parse(raw), url.hash.slice(1));
assert.equal(snapshot.version, 1);
assert(
  snapshot.entries.some(
    (e) => e.item.type === "user_message" && e.item.text.includes("echo hello"),
  ),
);
assert(snapshot.entries.some((e) => e.item.type === "assistant_message"));
assert(
  !snapshot.entries.some((e) => e.item.type === "tool_call" && e.item.detail.type === "shell"),
);
if (process.argv.includes("--collaboration")) {
  assert(snapshot.collaboration);
  assert.equal(snapshot.collaboration.agentId, created.agent_id);
  assert(snapshot.collaboration.accessToken.length > 0);
  assert(snapshot.collaboration.daemonPublicKeyB64.length > 0);
  assert(Number.isFinite(Date.parse(snapshot.collaboration.expiresAt)));
} else {
  assert.equal(snapshot.collaboration, undefined);
}
assert(Number.isFinite(Date.parse(created.expires_at)));
console.log(`PASS browser decrypted Rust share: ${snapshot.entries.length} projected rows`);
