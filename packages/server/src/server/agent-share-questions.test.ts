import { describe, expect, it, vi } from "vitest";
import type { AgentPermissionRequest } from "@getpaseo/protocol/agent-types";
import { prepareSharedQuestionResponse } from "./agent-share-questions.js";
import { WebSocket } from "ws";
import { WSOutboundMessageSchema, type SessionInboundMessage } from "@getpaseo/protocol/messages";
import type { AgentPermissionResponse } from "@getpaseo/protocol/agent-types";
import { createTestPaseoDaemon } from "./test-utils/paseo-daemon.js";
import { createTestAgentClient } from "./test-utils/fake-agent-client.js";
import { DaemonClient } from "./test-utils/daemon-client.js";
import { AgentShareAccessStore } from "./agent-share-access.js";

const request: AgentPermissionRequest = {
  id: "question-1",
  provider: "codex",
  name: "request_user_input",
  kind: "question",
  input: {
    questions: [
      {
        header: "Color",
        question: "Which color?",
        options: [{ label: "Red" }, { label: "Blue" }],
        allowOther: true,
      },
      {
        header: "Fruit",
        question: "Which fruit?",
        options: [{ label: "Apple" }, { label: "Pear" }],
        multiSelect: true,
        allowOther: true,
      },
      { header: "Note", question: "Any details?", options: [] },
    ],
    providerContext: "trusted-context",
  },
};

describe("shared question responses", () => {
  it.each(["tool", "plan", "mode", "other"] as const)("keeps %s approvals on the host", (kind) => {
    expect(() =>
      prepareSharedQuestionResponse({ ...request, kind }, { behavior: "allow" }),
    ).toThrow("Execution permissions must be approved by the host owner");
  });

  it("rejects stale questions and extra permission updates", () => {
    expect(() => prepareSharedQuestionResponse(undefined, { behavior: "allow" })).toThrow(
      "already been answered",
    );
    expect(() =>
      prepareSharedQuestionResponse(request, {
        behavior: "allow",
        updatedInput: { questionAnswers: [] },
        updatedPermissions: [{ allow: "everything" }],
      }),
    ).toThrow("Invalid question answer");
    expect(() =>
      prepareSharedQuestionResponse(request, {
        behavior: "allow",
        updatedInput: { questionAnswers: [], questions: [] },
      }),
    ).toThrow("Invalid question answer");
    expect(() =>
      prepareSharedQuestionResponse(request, { behavior: "deny", message: "Approve instead" }),
    ).toThrow("Invalid question answer");
  });

  it.each([
    [{ selectedOptions: [0, 1], text: "" }],
    [{ selectedOptions: [8], text: "" }],
    [{ selectedOptions: [0, 0], text: "" }],
    [{ selectedOptions: [], text: "" }],
    [{ selectedOptions: [], text: "unlisted" }],
  ])("rejects incomplete or invalid answers %#", (answer) => {
    const restricted: AgentPermissionRequest = {
      ...request,
      input: {
        questions: [
          {
            header: "Color",
            question: "Color?",
            options: [{ label: "Red" }, { label: "Blue" }],
          },
        ],
      },
    };
    expect(() =>
      prepareSharedQuestionResponse(restricted, {
        behavior: "allow",
        updatedInput: { questionAnswers: [answer] },
      }),
    ).toThrow();
  });

  it("builds single, multi-select and custom answers from the host's original question", () => {
    expect(
      prepareSharedQuestionResponse(request, {
        behavior: "allow",
        updatedInput: {
          questionAnswers: [
            { selectedOptions: [1], text: "" },
            { selectedOptions: [0, 1], text: "Banana" },
            { selectedOptions: [], text: "A custom note" },
          ],
        },
      }),
    ).toEqual({
      behavior: "allow",
      updatedInput: {
        ...request.input,
        answers: { Color: "Blue", Fruit: "Apple, Pear, Banana", Note: "A custom note" },
      },
    });
  });
});

it("routes a share answer through the real daemon while refusing approvals, forged inputs, stale and foreign requests", async () => {
  const received: AgentPermissionResponse[] = [];
  const permissionTemplate: Pick<AgentPermissionRequest, "kind" | "name" | "input"> = {
    kind: "question",
    name: request.name,
    input: request.input,
  };
  const testDaemon = await createTestPaseoDaemon({
    mcpEnabled: false,
    pluginsEnabled: false,
    agentClients: {
      claude: createTestAgentClient("claude", {
        permissionRequest: permissionTemplate,
        onPermissionResponse: (response) => received.push(response),
      }),
    },
  });
  const url = `ws://127.0.0.1:${testDaemon.port}/ws`;
  const owner = new DaemonClient({ url, appVersion: "0.10.0-beta.1" });
  const visitor = new WebSocket(url);
  const messages: unknown[] = [];
  visitor.on("message", (raw) => messages.push(JSON.parse(raw.toString())));
  async function waitForMessage(type: string, requestId?: string) {
    let found: unknown;
    await vi.waitFor(
      () => {
        found = messages.find((raw) => {
          const parsed = WSOutboundMessageSchema.parse(raw);
          if (parsed.type !== "session" || parsed.message.type !== type) return false;
          if (!requestId) return true;
          return (
            "requestId" in parsed.message.payload && parsed.message.payload.requestId === requestId
          );
        });
        expect(
          found,
          `Missing ${type} (${requestId ?? "any"}); received: ${JSON.stringify(messages)}`,
        ).not.toBeUndefined();
      },
      { timeout: 15000 },
    );
    return WSOutboundMessageSchema.parse(found);
  }
  function send(message: SessionInboundMessage) {
    visitor.send(JSON.stringify({ type: "session", message }));
  }
  try {
    await owner.connect();
    const agent = await owner.createAgent({
      provider: "claude",
      cwd: testDaemon.paseoHome,
      initialPrompt: "rm -f permission.txt",
      modeId: "default",
    });
    const pendingAgent = await owner.waitForAgentUpsert(
      agent.id,
      (snapshot) => snapshot.pendingPermissions.length === 1,
    );
    const question = pendingAgent.pendingPermissions[0];
    const grants = new AgentShareAccessStore(testDaemon.paseoHome);
    const grant = await grants.create(agent.id);
    await vi.waitFor(() => expect(visitor.readyState).toBe(WebSocket.OPEN));
    visitor.send(
      JSON.stringify({
        type: "hello",
        clientId: "question-share-test",
        clientType: "browser",
        protocolVersion: 1,
        auth: { kind: "agentShare", token: grant.accessToken },
      }),
    );
    await waitForMessage("status");
    send({
      type: "agent_permission_response",
      agentId: "foreign-agent",
      requestId: "foreign-question",
      response: { behavior: "allow" },
    });
    await waitForMessage("rpc_error", "foreign-question");
    send({
      type: "agent_permission_response",
      agentId: agent.id,
      requestId: question.id,
      response: {
        behavior: "allow",
        updatedInput: { questionAnswers: [] },
        updatedPermissions: [{ allow: "all" }],
      },
    });
    await waitForMessage("rpc_error", question.id);
    expect(received).toEqual([]);
    messages.length = 0;
    send({
      type: "agent_permission_response",
      agentId: agent.id,
      requestId: question.id,
      response: {
        behavior: "allow",
        updatedInput: {
          questionAnswers: [
            { selectedOptions: [1], text: "" },
            { selectedOptions: [0, 1], text: "Banana" },
            { selectedOptions: [], text: "Details" },
          ],
        },
      },
    });
    await waitForMessage("agent_permission_resolved", question.id);
    expect(received).toEqual([
      {
        behavior: "allow",
        updatedInput: {
          ...request.input,
          answers: { Color: "Blue", Fruit: "Apple, Pear, Banana", Note: "Details" },
        },
      },
    ]);
    await owner.waitForAgentUpsert(
      agent.id,
      (snapshot) => snapshot.pendingPermissions.length === 0,
    );
    messages.length = 0;
    send({
      type: "agent_permission_response",
      agentId: agent.id,
      requestId: question.id,
      response: { behavior: "allow", updatedInput: { questionAnswers: [] } },
    });
    const rejected = await waitForMessage("rpc_error", question.id);
    expect(JSON.stringify(rejected)).toContain("already been answered");
    expect(received).toHaveLength(1);
    await owner.waitForAgentUpsert(agent.id, (snapshot) => snapshot.status !== "running");
    permissionTemplate.kind = "tool";
    await owner.sendMessage(agent.id, "rm -f permission.txt");
    const approval = await owner.waitForAgentUpsert(
      agent.id,
      (snapshot) => snapshot.pendingPermissions.length === 1,
    );
    const approvalId = approval.pendingPermissions[0].id;
    messages.length = 0;
    send({
      type: "agent_permission_response",
      agentId: agent.id,
      requestId: approvalId,
      response: { behavior: "allow" },
    });
    expect(JSON.stringify(await waitForMessage("rpc_error", approvalId))).toContain("host owner");
    expect(received).toHaveLength(1);
    await owner.respondToPermissionAndWait(agent.id, approvalId, {
      behavior: "deny",
      message: "Host denied execution",
    });
    expect(received).toHaveLength(2);
  } finally {
    visitor.close();
    await owner.close();
    await testDaemon.close();
  }
}, 60000);
