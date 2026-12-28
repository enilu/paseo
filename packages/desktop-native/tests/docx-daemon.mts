/** Opt-in document-content test using the installed Codex provider and a disposable daemon. */
import { watchFile, unwatchFile } from "node:fs";
import { mkdir as mkdirAsync, writeFile as writeFileAsync } from "node:fs/promises";
import path from "node:path";
import pino from "pino";
import { createTestPaseoDaemon } from "../../server/src/server/test-utils/paseo-daemon.js";
import { CodexAppServerAgentClient } from "../../server/src/server/agent/providers/codex-app-server-agent.js";
import { DaemonClient } from "../../server/src/server/test-utils/daemon-client.js";

const root = process.env.PASEO_NATIVE_TEST_ROOT;
if (!root || !path.isAbsolute(root)) throw new Error("An explicit absolute test root is required");
const workspace = path.join(root, "workspace");
await mkdirAsync(workspace, { recursive: true });
await writeFileAsync(
  path.join(workspace, "AGENTS.md"),
  "Disposable DOCX verification workspace. Read only the uploaded test documents. Use Python standard-library zipfile and XML parsing for Word documents. Do not inspect unrelated workspaces or credentials. Do not modify the uploaded files.\n",
);
const daemon = await createTestPaseoDaemon({
  listen: "127.0.0.1",
  listenPort: 0,
  paseoHomeRoot: path.join(root, "daemon"),
  staticDir: path.join(root, "static"),
  cleanup: false,
  mcpEnabled: false,
  relayEnabled: false,
  pluginsEnabled: false,
  agentClients: { codex: new CodexAppServerAgentClient(pino({ level: "warn" })) },
});
const endpoint = `ws://127.0.0.1:${daemon.port}/ws`;
const client = new DaemonClient({ url: endpoint, appVersion: "0.18.2" });
await client.connect();
const created = await client.createWorkspace({ source: { kind: "directory", path: workspace } });
if (!created.workspace) throw new Error("Test workspace creation failed");
const shutdownFile = path.join(root, "shutdown.request");
await writeFileAsync(
  path.join(root, "connection.json"),
  JSON.stringify(
    { endpoint, workspaceId: created.workspace.id, shutdownFile, pid: process.pid },
    null,
    2,
  ),
);
console.log(JSON.stringify({ endpoint, workspaceId: created.workspace.id, pid: process.pid }));
await new Promise<void>((resolve) => {
  watchFile(shutdownFile, { interval: 100 }, (current) => {
    if (current.size > 0) resolve();
  });
});
unwatchFile(shutdownFile);
await client.close();
await daemon.close();
