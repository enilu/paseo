import { buildDaemonWebSocketUrl } from "@getpaseo/protocol/daemon-endpoints";
import type { HostProfile } from "@/types/host-connection";

export function resolveAgentShareBaseUrl(
  host: Pick<HostProfile, "connections" | "preferredConnectionId"> | undefined,
  activeConnectionId: string | null,
): string | null {
  if (!host) return null;
  const direct = host.connections.filter((connection) => connection.type === "directTcp");
  const connection =
    direct.find((candidate) => candidate.id === activeConnectionId) ??
    direct.find((candidate) => candidate.id === host.preferredConnectionId) ??
    direct[0];
  if (!connection) return null;
  try {
    const url = new URL(
      buildDaemonWebSocketUrl(connection.endpoint, { useTls: connection.useTls ?? false }),
    );
    url.protocol = url.protocol === "wss:" ? "https:" : "http:";
    return url.origin;
  } catch {
    return null;
  }
}
