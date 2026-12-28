import { describe, expect, it } from "vitest";
import type { HostConnection } from "@/types/host-connection";
import { resolveAgentShareBaseUrl } from "./host-url";

const connections: HostConnection[] = [
  { id: "local", type: "directPipe", path: "local-daemon" },
  { id: "a", type: "directTcp", endpoint: "host-a.test:443", useTls: true },
  { id: "b", type: "directTcp", endpoint: "host-b.test:8080", useTls: false },
];

describe("share address follows the session's host", () => {
  it("uses the active direct address ahead of the preferred address", () => {
    expect(resolveAgentShareBaseUrl({ connections, preferredConnectionId: "a" }, "b")).toBe(
      "http://host-b.test:8080",
    );
  });

  it("uses a saved direct address when connected locally or through a relay", () => {
    expect(resolveAgentShareBaseUrl({ connections, preferredConnectionId: "a" }, "local")).toBe(
      "https://host-a.test",
    );
  });

  it("keeps different hosts' share origins separate", () => {
    expect(
      resolveAgentShareBaseUrl({ connections: [connections[2]], preferredConnectionId: "b" }, null),
    ).toBe("http://host-b.test:8080");
  });

  it("does not treat a relay, SSH, or routed address as a share service", () => {
    expect(resolveAgentShareBaseUrl(undefined, null)).toBeNull();
    expect(
      resolveAgentShareBaseUrl(
        { connections: [connections[0]], preferredConnectionId: "local" },
        "local",
      ),
    ).toBeNull();
  });

  it("preserves IPv6 and rejects malformed configured addresses", () => {
    expect(
      resolveAgentShareBaseUrl(
        {
          connections: [{ id: "v6", type: "directTcp", endpoint: "[::1]:6767" }],
          preferredConnectionId: null,
        },
        null,
      ),
    ).toBe("http://[::1]:6767");
    expect(
      resolveAgentShareBaseUrl(
        {
          connections: [{ id: "bad", type: "directTcp", endpoint: "invalid host" }],
          preferredConnectionId: null,
        },
        null,
      ),
    ).toBeNull();
  });
});
