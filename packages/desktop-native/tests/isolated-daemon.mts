/** Real Paseo daemon + fake providers. Never connects to the user's daemon or AI accounts. */
import { mkdir, writeFile } from "node:fs/promises";
import { watchFile, unwatchFile } from "node:fs";
import { execFileSync } from "node:child_process";
import path from "node:path";
import { WebSocket, WebSocketServer } from "ws";
import { createServer } from "node:http";
import { handleAgentShareApi } from "../../website/src/agent-share-api.js";
import { createTestPaseoDaemon } from "../../server/src/server/test-utils/paseo-daemon.js";
import { createTestAgentClient } from "../../server/src/server/test-utils/fake-agent-client.js";
import { DaemonClient } from "../../server/src/server/test-utils/daemon-client.js";

const root = process.env.PASEO_NATIVE_TEST_ROOT;
if (!root || !path.isAbsolute(root))
  throw new Error("Set PASEO_NATIVE_TEST_ROOT to an absolute runtime directory");
await mkdir(root, { recursive: true });
const workspacePath = path.join(root, "workspace");
await mkdir(workspacePath, { recursive: true });
if (process.env.PASEO_NATIVE_TEST_GIT === "1") {
  const git = (...args: string[]) => execFileSync("git", args, { cwd: workspacePath });
  git("init");
  await writeFile(path.join(workspacePath, "README.md"), "Disposable native-client fixture\n");
  git("add", "README.md");
  git(
    "-c",
    "user.name=Native Fixture",
    "-c",
    "user.email=fixture@example.invalid",
    "commit",
    "-m",
    "Fixture",
  );
}
const daemon = await createTestPaseoDaemon({
  listen: "127.0.0.1",
  listenPort: 0,
  paseoHomeRoot: path.join(root, "daemon"),
  staticDir: path.join(root, "static"),
  cleanup: false,
  mcpEnabled: false,
  relayEnabled: process.env.PASEO_NATIVE_TEST_RELAY === "1",
  // Never dial a public Relay from this fixture. Grant generation only needs local pairing metadata.
  relayEndpoint: "127.0.0.1:9",
  relayUseTls: false,
  relayPublicUseTls: false,
  pluginsEnabled: false,
  agentClients: {
    claude: createTestAgentClient("claude"),
    codex: createTestAgentClient("codex", {
      permissionRequest: {
        kind: "question",
        name: "AskUserQuestion",
        input: {
          questions: [
            {
              header: "Language",
              question: "选择实现语言",
              options: [{ label: "Rust", description: "Native desktop" }, { label: "TypeScript" }],
              multiSelect: false,
              allowOther: true,
            },
          ],
        },
      },
      onPermissionResponse: (response) => console.log("question response:", response.behavior),
    }),
  },
});
const client = new DaemonClient({ url: `ws://127.0.0.1:${daemon.port}/ws`, appVersion: "0.18.2" });
await client.connect();
const result = await client.createWorkspace({ source: { kind: "directory", path: workspacePath } });
// A disposable proxy can drop client sockets without stopping the daemon or its agents.
const proxy = new WebSocketServer({ host: "127.0.0.1", port: 0 });
await new Promise<void>((resolve) => proxy.once("listening", resolve));
proxy.on("connection", (downstream) => {
  const upstream = new WebSocket(`ws://127.0.0.1:${daemon.port}/ws`);
  const buffered: Array<{ data: WebSocket.RawData; binary: boolean }> = [];
  downstream.on("message", (data, binary) => {
    if (upstream.readyState === WebSocket.OPEN) upstream.send(data, { binary });
    else buffered.push({ data, binary });
  });
  upstream.on("open", () => {
    for (const { data, binary } of buffered) upstream.send(data, { binary });
    buffered.length = 0;
  });
  upstream.on("message", (data, binary) => {
    if (downstream.readyState === WebSocket.OPEN) downstream.send(data, { binary });
  });
  downstream.on("close", () => upstream.close());
  upstream.on("close", () => downstream.close());
  upstream.on("error", () => downstream.terminate());
  downstream.on("error", () => upstream.terminate());
});
const address = proxy.address();
if (!address || typeof address === "string") throw new Error("Proxy address unavailable");
const disconnectFile = path.join(root, "disconnect.request");
// Use the production website handler with an in-memory store; never upload test content externally.
const shares = new Map<string, string>();
const shareServer = createServer(async (request, response) => {
  try {
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(Buffer.from(chunk));
    const body = Buffer.concat(chunks);
    const shareResponse = await handleAgentShareApi(
      new Request(`http://${request.headers.host}${request.url}`, {
        method: request.method,
        body: request.method === "POST" ? body : undefined,
      }),
      {
        get: async (key) => shares.get(key) ?? null,
        put: async (key, value) => {
          shares.set(key, value);
        },
      },
    );
    response.writeHead(shareResponse.status, Object.fromEntries(shareResponse.headers));
    response.end(Buffer.from(await shareResponse.arrayBuffer()));
  } catch {
    response.writeHead(500);
    response.end();
  }
});
await new Promise<void>((resolve) => shareServer.listen(0, "127.0.0.1", resolve));
const shareAddress = shareServer.address();
if (!shareAddress || typeof shareAddress === "string") throw new Error("Share address unavailable");
watchFile(disconnectFile, { interval: 100 }, (current, previous) => {
  if (current.mtimeMs !== previous.mtimeMs && current.size > 0) {
    for (const socket of proxy.clients) socket.terminate();
  }
});
const info = {
  endpoint: `ws://127.0.0.1:${address.port}/ws`,
  workspaceId: result.workspace!.id,
  disconnectFile,
  shareBaseUrl: `http://127.0.0.1:${shareAddress.port}`,
};
await writeFile(path.join(root, "connection.json"), JSON.stringify(info, null, 2));
console.log(JSON.stringify(info));
await client.close();
let closing = false;
async function close() {
  if (closing) return;
  closing = true;
  unwatchFile(disconnectFile);
  for (const socket of proxy.clients) socket.terminate();
  proxy.close();
  shareServer.close();
  await daemon.close();
  process.exit(0);
}
process.on("SIGINT", close);
process.on("SIGTERM", close);
