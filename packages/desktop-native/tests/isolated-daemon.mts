/** Real Paseo daemon + fake providers. Never connects to the user's daemon or AI accounts. */
import { appendFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { watchFile, unwatchFile, existsSync, readFileSync } from "node:fs";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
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
const archiveModeFile = path.join(root, "archive-mode.txt");
const questionMode = process.env.PASEO_NATIVE_TEST_QUESTIONS === "1";
if (process.argv.includes("--supervise-restarts")) {
  await superviseRestarts(root);
  process.exit(0);
}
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
  listenPort: Number(process.env.PASEO_NATIVE_TEST_PORT ?? 0),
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
            ...(questionMode
              ? [
                  {
                    header: "验证范围",
                    question: "选择需要验证的范围，可以多选，也可以补充其他内容。",
                    options: [
                      {
                        label: "单元测试",
                        description: "验证状态和回答逻辑。",
                        preview: "question_model: passed",
                      },
                      { label: "界面测试", description: "验证实际的标签切换和输入。" },
                    ],
                    multiSelect: true,
                    allowOther: true,
                  },
                  {
                    header: "补充说明",
                    question: "还有哪些需要补充的要求？",
                    options: [],
                    placeholder: "输入补充说明...",
                  },
                ]
              : []),
          ],
        },
      },
      onPermissionResponse: (response) => {
        console.log("question response:", response.behavior);
        if (questionMode)
          void appendFile(
            path.join(root, "question-responses.jsonl"),
            `${JSON.stringify(response)}\n`,
          );
      },
    }),
  },
});
const client = new DaemonClient({ url: `ws://127.0.0.1:${daemon.port}/ws`, appVersion: "0.18.2" });
await client.connect();
const result = await client.createWorkspace({
  source: { kind: "directory", path: workspacePath },
  title: process.env.PASEO_NATIVE_TEST_ARCHIVE === "1" ? "Archive speed" : undefined,
});
let archiveFailure: { workspaceId: string; dirtyFile: string } | undefined;
if (questionMode) {
  await client.createAgent({
    workspaceId: result.workspace!.id,
    config: {
      provider: "codex",
      cwd: workspacePath,
      title: "Question tabs fixture",
      modeId: "default",
    },
    initialPrompt: "echo hello",
  });
}
if (process.env.PASEO_NATIVE_TEST_FORK === "1") {
  await client.createAgent({
    workspaceId: result.workspace!.id,
    config: { provider: "claude", cwd: workspacePath, title: "Fork performance fixture" },
    initialPrompt: `Review this disposable fixture. ${"上下文示例 ".repeat(6000)}`,
  });
}
if (process.env.PASEO_NATIVE_TEST_ARCHIVE === "1") {
  const worktree = await client.createWorkspace({
    title: "Archive failure recovery",
    source: {
      kind: "worktree",
      cwd: workspacePath,
      action: "branch-off",
      baseBranch: execFileSync("git", ["branch", "--show-current"], {
        cwd: workspacePath,
        encoding: "utf8",
      }).trim(),
      branchName: "native-archive-recovery",
    },
  });
  if (!worktree.workspace)
    throw new Error(`Archive fixture worktree creation failed: ${JSON.stringify(worktree)}`);
  const dirtyFile = path.join(worktree.workspace!.workspaceDirectory, "archive-test-dirty.txt");
  await writeFile(dirtyFile, "native archive failure fixture\n");
  archiveFailure = { workspaceId: worktree.workspace!.id, dirtyFile };
  await client.createAgent({
    workspaceId: worktree.workspace!.id,
    config: {
      provider: "claude",
      cwd: worktree.workspace!.workspaceDirectory,
      title: "Archive failure draft",
    },
  });
}
// A disposable proxy can drop client sockets without stopping the daemon or its agents.
const proxy = new WebSocketServer({ host: "127.0.0.1", port: 0 });
await new Promise<void>((resolve) => proxy.once("listening", resolve));
proxy.on("connection", (downstream) => {
  const upstream = new WebSocket(`ws://127.0.0.1:${daemon.port}/ws`);
  const buffered: Array<{ data: WebSocket.RawData; binary: boolean }> = [];
  downstream.on("message", (data, binary) => {
    let forwarded = data;
    const forward = () => {
      if (upstream.readyState === WebSocket.OPEN) upstream.send(forwarded, { binary });
      else buffered.push({ data: forwarded, binary });
    };
    let archive = false;
    if (!binary && process.env.PASEO_NATIVE_TEST_ARCHIVE === "1") {
      const parsed = JSON.parse(data.toString());
      archive = (parsed.message ?? parsed).type === "archive_workspace_request";
      if (
        archive &&
        existsSync(archiveModeFile) &&
        readFileSync(archiveModeFile, "utf8").trim() === "reject"
      ) {
        (parsed.message ?? parsed).workspaceId = "archive-fixture-missing-target";
        forwarded = Buffer.from(JSON.stringify(parsed));
      }
    }
    if (archive)
      setTimeout(forward, Number(process.env.PASEO_NATIVE_TEST_ARCHIVE_DELAY_MS ?? 1500));
    else forward();
  });
  upstream.on("open", () => {
    for (const { data, binary } of buffered) upstream.send(data, { binary });
    buffered.length = 0;
  });
  upstream.on("message", (data, binary) => {
    const send = () => {
      if (downstream.readyState === WebSocket.OPEN) downstream.send(data, { binary });
    };
    const delayFile = path.join(root, "fork-delay-ms.txt");
    const parsed = !binary ? JSON.parse(data.toString()) : null;
    if (
      (parsed?.message ?? parsed)?.type === "agent.fork_context.response" &&
      existsSync(delayFile)
    )
      setTimeout(send, Number(readFileSync(delayFile, "utf8").trim()));
    else send();
  });
  downstream.on("close", () => upstream.close());
  upstream.on("close", () => downstream.close());
  upstream.on("error", () => downstream.terminate());
  downstream.on("error", () => upstream.terminate());
});
const address = proxy.address();
if (!address || typeof address === "string") throw new Error("Proxy address unavailable");
const disconnectFile = path.join(root, "disconnect.request");
const fixtureShutdownFile = path.join(root, "shutdown.request");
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
  pid: process.pid,
  daemonEndpoint: `ws://127.0.0.1:${daemon.port}/ws`,
  endpoint: `ws://127.0.0.1:${address.port}/ws`,
  workspaceId: result.workspace!.id,
  disconnectFile,
  shareBaseUrl: `http://127.0.0.1:${shareAddress.port}`,
  archiveFailure,
  archiveModeFile,
  shutdownFile: fixtureShutdownFile,
};
await writeFile(path.join(root, "connection.json"), JSON.stringify(info, null, 2));
console.log(JSON.stringify(info));
await client.close();
let closing = false;
async function close() {
  if (closing) return;
  closing = true;
  unwatchFile(disconnectFile);
  unwatchFile(fixtureShutdownFile);
  for (const socket of proxy.clients) socket.terminate();
  proxy.close();
  shareServer.close();
  await daemon.close();
  process.exit(0);
}
process.on("SIGINT", close);
process.on("SIGTERM", close);
watchFile(fixtureShutdownFile, { interval: 100 }, (current, previous) => {
  if (current.mtimeMs !== previous.mtimeMs && current.size > 0) void close();
});

/** Runs the real fixture in a disposable process, killing and restarting it on the same port/home. */
async function superviseRestarts(taskRoot: string): Promise<void> {
  let child: ChildProcess | undefined;
  let port = 0;
  let supervisorClosing = false;
  let restarting = false;
  let restartRequested = false;
  let count = 0;
  const restartFile = path.join(taskRoot, "restart.request");
  const shutdownFile = path.join(taskRoot, "shutdown.request");
  const eventsFile = path.join(taskRoot, "restart-events.jsonl");
  const log = async (event: string, extra = {}) => {
    const entry = { event, at: new Date().toISOString(), count, ...extra };
    console.log(JSON.stringify(entry));
    await appendFile(eventsFile, `${JSON.stringify(entry)}\n`);
  };
  const stop = async () => {
    const current = child;
    if (!current || current.exitCode !== null || current.signalCode !== null) return;
    const exited = once(current, "exit");
    if (process.platform === "win32") {
      try {
        execFileSync("taskkill", ["/PID", String(current.pid), "/T", "/F"], {
          windowsHide: true,
          stdio: "ignore",
        });
      } catch {
        // taskkill can report a child that exited during tree enumeration even after killing its parent.
        current.kill("SIGKILL");
      }
    } else {
      current.kill("SIGKILL");
    }
    await exited;
    child = undefined;
  };
  const start = async () => {
    const current = spawn(process.execPath, ["--import", "tsx", fileURLToPath(import.meta.url)], {
      env: {
        ...process.env,
        PASEO_NATIVE_TEST_ROOT: taskRoot,
        PASEO_NATIVE_TEST_PORT: String(port),
      },
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    });
    child = current;
    current.stdout?.on("data", (chunk) => process.stdout.write(chunk));
    current.stderr?.on("data", (chunk) => process.stderr.write(chunk));
    const deadline = Date.now() + 45_000;
    while (Date.now() < deadline) {
      if (current.exitCode !== null || current.signalCode !== null)
        throw new Error("Fixture exited before ready");
      const childInfo = await readFile(path.join(taskRoot, "connection.json"), "utf8").then(
        (raw) => JSON.parse(raw) as { pid: number; daemonEndpoint: string; workspaceId: string },
        () => null,
      );
      if (childInfo?.pid === current.pid) {
        const actualPort = Number(new URL(childInfo.daemonEndpoint).port);
        if (port !== 0 && actualPort !== port)
          throw new Error("Daemon restarted on a different port");
        port = actualPort;
        return childInfo;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error("Fixture startup timed out");
  };
  const closeSupervisor = async () => {
    if (supervisorClosing) return;
    supervisorClosing = true;
    unwatchFile(restartFile);
    unwatchFile(shutdownFile);
    await stop();
    process.exit(0);
  };
  process.on("SIGINT", () => void closeSupervisor());
  process.on("SIGTERM", () => void closeSupervisor());
  try {
    const initialInfo = await start();
    await writeFile(
      path.join(taskRoot, "supervisor.json"),
      JSON.stringify({ ...initialInfo, restartFile, shutdownFile }, null, 2),
    );
    await log("ready", { pid: child?.pid, port });
    watchFile(shutdownFile, { interval: 100 }, (current, previous) => {
      if (current.mtimeMs !== previous.mtimeMs && current.size > 0) void closeSupervisor();
    });
    watchFile(restartFile, { interval: 100 }, (current, previous) => {
      if (current.mtimeMs === previous.mtimeMs || current.size === 0 || supervisorClosing) return;
      restartRequested = true;
      if (restarting) return;
      restarting = true;
      void (async () => {
        do {
          restartRequested = false;
          count += 1;
          const oldPid = child?.pid;
          await stop();
          const listening = await fetch(`http://127.0.0.1:${port}/api/health`, {
            signal: AbortSignal.timeout(1000),
          }).then(
            () => true,
            () => false,
          );
          if (listening) throw new Error("Daemon port still answers after the process was killed");
          await log("stopped", { pid: oldPid, port });
          await new Promise((resolve) => setTimeout(resolve, 6000));
          if (supervisorClosing) return;
          await start();
          await log("restarted", { pid: child?.pid, port });
        } while (restartRequested);
        restarting = false;
      })().catch(async (error: unknown) => {
        await log("failed", { error: error instanceof Error ? error.message : String(error) });
        await closeSupervisor();
      });
    });
    await new Promise(() => {});
  } catch (error) {
    await stop();
    throw error;
  }
}
