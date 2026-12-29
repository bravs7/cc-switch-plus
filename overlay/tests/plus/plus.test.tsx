import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { PanelRow, TrayPanelState } from "@/tray-panel/api";
import { trayPanelApi } from "@/tray-panel/api";
import {
  ManagedAccountsGroup,
  type GroupAccountRow,
} from "@/components/settings/auth/ManagedAccountsGroup";
import type {
  Advice,
  AnnouncedReset,
  FreeProfile,
  PlusState,
} from "@/plus/api";

const calls = vi.hoisted(() => new Map<string, (args: any) => unknown>());
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...(await original<typeof import("@tauri-apps/api/core")>()),
  invoke: vi.fn(async (command: string, args: unknown) => {
    const answer = calls.get(command);
    if (!answer) throw new Error(`not expected: ${command}`);
    return answer(args);
  }),
}));

const advice = (more: Partial<Advice> = {}): Advice => ({
  service: "codex",
  accountId: "b",
  login: "b@example.test",
  kind: "use",
  weekly: { left: 60.4, resetsAt: 1_800_000_000 },
  cards: [{ app: "codex", id: "card-b" }],
  ...more,
});
const plus = (more: Partial<PlusState> = {}): PlusState => ({
  advice: [advice()],
  earlyResets: [],
  announced: [],
  quotas: [],
  ...more,
});
const reset = (more: Partial<AnnouncedReset> = {}): AnnouncedReset => ({
  service: "codex",
  kind: "expected",
  at: 1_800_000_000,
  url: "https://x.com/i/status/1",
  text: "Lands by 4pm PST.",
  source: "tokenusage.dev",
  ...more,
});
const account = (
  id: string,
  more: Partial<GroupAccountRow> = {},
): GroupAccountRow => ({
  id,
  login: `${id}@example.test`,
  details: ["Business"],
  isDefault: false,
  needsReauth: false,
  users: [],
  ...more,
});

let client: QueryClient;
beforeEach(() => {
  calls.clear();
  calls.set("plus_state", () => plus());
  calls.set("get_settings", () => ({ officialQuotaManualOnly: false }));
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
});
const show = (ui: ReactElement) =>
  render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);

function Group({ slug, rows }: { slug: string; rows: GroupAccountRow[] }) {
  return (
    <ManagedAccountsGroup
      slug={slug}
      name="Service"
      iconName="openai"
      help=""
      accounts={rows}
      status="ready"
      statusErrorText=""
      onRetryStatus={() => {}}
      emptyText="No accounts"
      onAdd={() => {}}
      canReauth
      onReauth={() => {}}
      settingDefault={false}
      onRemove={() => {}}
      removing={false}
      login={{
        starting: false,
        polling: false,
        pollingState: "idle",
        deviceCode: null,
        error: null,
        onCancel: () => {},
        onRetry: () => {},
      }}
    />
  );
}

describe("account groups", () => {
  it("marks one account and explains why", async () => {
    show(<Group slug="chatgpt" rows={[account("a"), account("b")]} />);
    const badge = await screen.findByText("Use now");
    expect(badge.title).toContain("60% of the week left");
    expect(badge.closest(".auth-account-row")).toHaveTextContent(
      "b@example.test",
    );
    expect(screen.getAllByText("Use now")).toHaveLength(1);
  });

  it("names the first account back when all are used up", async () => {
    calls.set("plus_state", () =>
      plus({ advice: [advice({ kind: "wait", backAt: 1_800_000_000 })] }),
    );
    show(<Group slug="chatgpt" rows={[account("a"), account("b")]} />);
    expect(await screen.findByText(/^Back first · /)).toBeInTheDocument();
    expect(screen.queryByText("Use now")).toBeNull();
  });

  it("says that the account in use is fine", async () => {
    calls.set("plus_state", () => plus({ advice: [advice({ kind: "keep" })] }));
    show(<Group slug="chatgpt" rows={[account("a"), account("b")]} />);
    const badge = await screen.findByText("In use");
    expect(badge.title).toContain("no need to switch");
  });

  it("never recommends an account that has to sign in again", async () => {
    show(<Group slug="chatgpt" rows={[account("b", { needsReauth: true })]} />);
    await waitFor(() => expect(client.isFetching()).toBe(0));
    expect(screen.queryByText("Use now")).toBeNull();
  });

  it("shows a reset that came early", async () => {
    calls.set("plus_state", () =>
      plus({
        earlyResets: [{ service: "codex", accountId: "a", at: 1_800_000_000 }],
      }),
    );
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    expect(await screen.findByText(/Reset early/)).toBeInTheDocument();
  });

  it("shows an announced reset with its post and source", async () => {
    const opened: string[] = [];
    calls.set("open_external", ({ url }) => opened.push(url));
    calls.set("plus_state", () => plus({ announced: [reset()] }));
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    const line = await screen.findByText(/^Next reset by /);
    expect(line.title).toBe("Lands by 4pm PST.");
    await userEvent.click(screen.getByRole("button", { name: "Post" }));
    await userEvent.click(
      screen.getByRole("button", { name: "tokenusage.dev" }),
    );
    expect(opened).toEqual([
      "https://x.com/i/status/1",
      "https://tokenusage.dev/resets",
    ]);
  });

  it.each([
    ["due", /^Last reset was due .+, not seen on your accounts yet$/],
    ["announced", /^Last reset around /],
    ["arrived", /^Last reset .+, seen on your accounts$/],
    ["saved", /^Saved reset announced, use it by /],
  ] as const)("says that a reset is %s", async (kind, text) => {
    calls.set("plus_state", () => plus({ announced: [reset({ kind })] }));
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.getByText("Next reset not announced yet")).toBeVisible();
  });

  it("shows the next reset and the last one together", async () => {
    calls.set("plus_state", () =>
      plus({ announced: [reset(), reset({ kind: "arrived" })] }),
    );
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    expect(await screen.findByText(/^Next reset by /)).toBeInTheDocument();
    expect(screen.getByText(/^Last reset /)).toBeInTheDocument();
    expect(screen.queryByText("Next reset not announced yet")).toBeNull();
  });

  it("shows no reset for a service without accounts", async () => {
    calls.set("plus_state", () => plus({ announced: [reset()] }));
    show(<Group slug="chatgpt" rows={[]} />);
    await waitFor(() => expect(client.isFetching()).toBe(0));
    expect(screen.queryByText(/^Next reset/)).toBeNull();
  });

  it("leaves other services as they are", () => {
    show(<Group slug="xai" rows={[account("b")]} />);
    expect(screen.getByText("b@example.test")).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("plus_state");
  });

  it("keeps the page usable when the additions fail", async () => {
    calls.delete("plus_state");
    calls.delete("plus_free_profiles");
    show(<Group slug="claude-official" rows={[account("b")]} />);
    await waitFor(() => expect(client.isFetching()).toBe(0));
    expect(screen.getByText("b@example.test")).toBeInTheDocument();
  });

  it("puts newer background limits on the page, never older ones", async () => {
    const key = (id: string) => ["codex_oauth", "quota", id];
    client.setQueryData(key("a"), { queriedAt: 10, planName: "Plus" });
    client.setQueryData(key("b"), { queriedAt: 30 });
    const quota = { queriedAt: 20, success: true } as never;
    calls.set("plus_state", () =>
      plus({
        quotas: ["a", "b", "c"].map((accountId) => ({
          service: "codex",
          accountId,
          quota,
        })),
      }),
    );
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    await screen.findByText("a@example.test");
    await waitFor(() =>
      expect(client.getQueryData(key("a"))).toEqual({
        queriedAt: 20,
        planName: "Plus",
        success: true,
      }),
    );
    expect(client.getQueryData(key("b"))).toEqual({ queriedAt: 30 });
    expect(client.getQueryData(key("c"))).toBeUndefined();
  });
});

describe("free profiles", () => {
  const profile = (more: Partial<FreeProfile>): FreeProfile => ({
    number: 11,
    login: "free@example.test",
    running: false,
    problem: null,
    quota: null,
    ...more,
  });

  it("stand below the Claude accounts and open with one click", async () => {
    const opened: number[] = [];
    calls.set("plus_free_profiles", () => [
      profile({}),
      profile({ number: 12, login: null, problem: "Another account" }),
    ]);
    calls.set("plus_open_free_profile", ({ number }) => opened.push(number));
    show(<Group slug="claude-official" rows={[account("pro")]} />);
    await userEvent.click(
      (await screen.findAllByRole("button", { name: "Open" }))[0],
    );
    expect(opened).toEqual([11]);
    expect(screen.getByText(/Another account/)).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Open" })[1]).toBeDisabled();
  });
});

describe("tray panel", () => {
  const row = (id: string, checked: boolean): PanelRow => ({
    kind: "provider",
    id: `prov:codex:${id}`,
    text: id,
    enabled: true,
    checked,
    provider: {
      name: id,
      hint: null,
      icon: null,
      iconColor: null,
      quota: null,
    },
  });
  const state = (used: string) =>
    ({
      problems: [],
      feedback: null,
      apps: [
        {
          app: "codex",
          name: "Codex",
          rows: ["card-a", "card-b"].map((id) => row(id, id === used)),
        },
      ],
    }) as unknown as TrayPanelState;

  it("names the account to change to and marks its row", async () => {
    calls.set("tray_panel_state", () => state("card-a"));
    const shown = await trayPanelApi.state();
    expect(shown.feedback).toBe("Use now: Codex card-b");
    expect(shown.apps[0].rows.map((r) => r.provider?.hint)).toEqual([
      null,
      "Use now",
    ]);
  });

  it("says nothing at the top while the right one is in use", async () => {
    calls.set("plus_state", () => plus({ advice: [advice({ kind: "keep" })] }));
    calls.set("tray_panel_state", () => state("card-b"));
    expect((await trayPanelApi.state()).feedback).toBeNull();
  });

  it("names the account that is back first when all are used up", async () => {
    calls.set("plus_state", () =>
      plus({ advice: [advice({ kind: "wait", backAt: 1_800_000_000 })] }),
    );
    calls.set("tray_panel_state", () => state("card-a"));
    const shown = await trayPanelApi.state();
    expect(shown.feedback).toMatch(/^Codex is used up. Back first: card-b, /);
    expect(shown.apps[0].rows[1].provider?.hint).toBeNull();
  });

  it("adds a reset that is on its way, and only that", async () => {
    const keep = [advice({ kind: "keep" })];
    calls.set("tray_panel_state", () => state("card-b"));
    calls.set("plus_state", () =>
      plus({ advice: keep, announced: [reset(), reset({ service: "agy" })] }),
    );
    const { feedback } = await trayPanelApi.state();
    expect(feedback).toMatch(/^Codex reset by [^·]+$/);
    calls.set("plus_state", () =>
      plus({ advice: keep, announced: [reset({ kind: "arrived" })] }),
    );
    expect((await trayPanelApi.state()).feedback).toBeNull();
  });

  it("still opens when the additions fail", async () => {
    calls.delete("plus_state");
    calls.set("tray_panel_state", () => state("card-a"));
    expect((await trayPanelApi.state()).feedback).toBeNull();
  });
});
