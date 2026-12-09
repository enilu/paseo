import { useEffect, useRef } from "react";
import type { AgentSnapshotPayload } from "@getpaseo/protocol/messages";
import type { CollaborativeAgentShareConnection } from "./collaborative-agent-share";
import { mountSharedSessionQuestions } from "./shared-session-questions";

interface SharedSessionQuestionsProps {
  connection: CollaborativeAgentShareConnection | null;
  agent: AgentSnapshotPayload | null;
  online: boolean;
  supported: boolean;
  expiresAt: string;
}

export function SharedSessionQuestions({
  connection,
  agent,
  online,
  supported,
  expiresAt,
}: SharedSessionQuestionsProps) {
  const container = useRef<HTMLDivElement>(null);
  const controller = useRef<ReturnType<typeof mountSharedSessionQuestions> | null>(null);
  useEffect(() => {
    if (!container.current || !connection) return;
    const mounted = mountSharedSessionQuestions(container.current, {
      answerQuestion: (requestId, answers) => connection.answerQuestion(requestId, answers),
    });
    controller.current = mounted;
    return () => {
      mounted.dispose();
      controller.current = null;
    };
  }, [connection]);
  useEffect(() => {
    const update = () =>
      controller.current?.update({
        permissions: agent?.pendingPermissions ?? [],
        online,
        supported,
        expired: Date.now() >= Date.parse(expiresAt),
      });
    update();
    const timer = setInterval(update, 1000);
    return () => clearInterval(timer);
  }, [connection, agent, online, supported, expiresAt]);
  return <div ref={container} className="share-questions" />;
}
