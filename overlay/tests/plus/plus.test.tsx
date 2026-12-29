import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, type ComponentProps, type ReactElement } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { PanelRow, TrayPanelState } from "@/tray-panel/api";
import { trayPanelApi } from "@/tray-panel/api";
import {
  ManagedAccountsGroup,
  type GroupAccountRow,
} from "@/components/settings/auth/ManagedAccountsGroup";
import { ProviderCard } from "@/components/providers/ProviderCard";
import type { Advice, FreeProfile, News, Notice, PlusState } from "@/plus/api";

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
  news: [],
  quotas: [],
  ...more,
});
const SOON = Math.floor(Date.now() / 1000) + 86_400;
const notice = (more: Partial<Notice> = {}): Notice => ({
  at: SOON,
  url: "https://x.com/i/status/1",
  text: "Lands by 4pm PST.",
  source: "tokenusage.dev",
  ...more,
});
const next = { ...notice(), overdue: false };
const news = (more: Partial<News> = {}): News => ({
  service: "codex",
  checked: true,
  more: null,
  next: null,
  last: null,
  saved: null,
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
    expect(badge.title).toMatch(/ 60% left until [A-Z][a-z]{2} \d+, /);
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

  it("does not build the limits anew when the advice moves", async () => {
    let built = 0;
    const Limits = () => {
      useEffect(() => void built++, []);
      return <span>limits</span>;
    };
    const rows = ["a", "b"].map((id) => account(id, { quota: <Limits /> }));
    show(<Group slug="chatgpt" rows={rows} />);
    await screen.findByText("Use now");
    calls.set("plus_state", () => plus({ advice: [] }));
    await client.refetchQueries({ queryKey: ["plus", "state"] });
    await waitFor(() => expect(screen.queryByText("Use now")).toBeNull());
    expect(built).toBe(2);
  });

  it("leaves the account in use to the label of Antigravity", async () => {
    const mine = { service: "agy" as const, accountId: "a" };
    const other = { ...mine, accountId: "b" };
    calls.set("auth_get_status", () => ({ accounts: [] }));
    calls.set("plus_state", () => plus({ advice: [advice(mine)] }));
    const rows = [account("a", { isDefault: true }), account("b")];
    show(<Group slug="agy" rows={rows} />);
    await waitFor(() =>
      expect(client.getQueryData(["plus", "state"])).toBeDefined(),
    );
    expect(screen.queryByText("Use now")).toBeNull();
    calls.set("plus_state", () => plus({ advice: [advice(other)] }));
    await client.refetchQueries({ queryKey: ["plus", "state"] });
    expect(await screen.findByText("Use now")).toBeInTheDocument();
  });

  it("shows an announced reset with its post and source", async () => {
    const opened: string[] = [];
    calls.set("open_external", ({ url }) => opened.push(url));
    calls.set("plus_state", () => plus({ news: [news({ next })] }));
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    const line = await screen.findByText(/^Next reset by /);
    expect(line.title).toBe("Lands by 4pm PST.");
    await userEvent.click(
      screen.getByRole("button", { name: /^Post: Next reset by / }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "tokenusage.dev" }),
    );
    expect(opened).toEqual([
      "https://x.com/i/status/1",
      "https://tokenusage.dev/resets",
    ]);
  });

  it.each<[string, Partial<News>, RegExp]>([
    ["overdue", { next: { ...next, overdue: true } }, /^Next reset was due /],
    [
      "without a time",
      { next: { ...next, at: null } },
      /^Next reset announced without a time$/,
    ],
    ["not announced", {}, /^Next reset not announced yet$/],
    ["not known", { checked: false }, /^Next reset not known right now$/],
    [
      "seen",
      { last: { ...notice(), state: "arrived" } },
      /^Last reset .+, seen on your accounts$/,
    ],
    ["over", { last: { ...notice(), state: "around" } }, /^Last reset around /],
    [
      "expired",
      { last: { ...notice(), state: "expired" } },
      /^Last reset .+, a saved one that has expired$/,
    ],
    ["saved", { saved: notice() }, /^Saved reset announced, use it by /],
    [
      "saved without an end",
      { saved: notice({ at: null }) },
      /^Saved reset announced$/,
    ],
  ])("says that a reset is %s", async (_, more, text) => {
    calls.set("plus_state", () => plus({ news: [news(more)] }));
    show(<Group slug="chatgpt" rows={[account("a")]} />);
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.getAllByText(/^Next reset/)).toHaveLength(1);
  });

  it("names more usage first, with the date of its end", async () => {
    const more = { ...notice({ at: SOON + 20 * 86_400 }), amount: "Up to 2x" };
    calls.set("plus_state", () =>
      plus({ news: [news({ service: "claude", more })] }),
    );
    show(<Group slug="claude-official" rows={[account("a")]} />);
    const line = await screen.findByText(
      /^Up to 2x usage until [A-Z][a-z]{2} \d+, /,
    );
    const below = screen.getByText("Next reset not announced yet");
    expect(line.compareDocumentPosition(below)).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    );
  });

  it("shows no reset for a service without accounts", async () => {
    calls.set("plus_state", () => plus({ news: [news({ next })] }));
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

describe("provider cards", () => {
  type Props = ComponentProps<typeof ProviderCard>;
  const card = (more: Partial<Props> = {}) => {
    const props = {
      provider: { id: "card-b", name: "Card B", settingsConfig: {} },
      appId: "codex",
      isCurrent: false,
      presentation: { buttons: [], chips: [] },
      ...more,
    } as unknown as Props;
    show(<ProviderCard {...props} />);
  };

  it.each<[string, Partial<Advice>, Partial<Props>, boolean]>([
    ["marks the card to use next", {}, {}, true],
    ["is quiet on the card in use", {}, { isCurrent: true }, false],
    ["is quiet while nothing is to be done", { kind: "keep" }, {}, false],
    ["is quiet on other cards", { cards: [] }, {}, false],
  ])("%s", async (_, more, props, marked) => {
    calls.set("plus_state", () => plus({ advice: [advice(more)] }));
    card(props);
    await waitFor(() =>
      expect(client.getQueryData(["plus", "state"])).toBeDefined(),
    );
    if (marked) expect(await screen.findByText("Use now")).toBeVisible();
    else expect(screen.queryByText("Use now")).toBeNull();
  });

  it("asks for nothing on the pages of other apps", () => {
    card({ appId: "gemini" as Props["appId"] });
    expect(invoke).not.toHaveBeenCalledWith("plus_state");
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
      (await screen.findAllByRole("button", { name: /^Open / }))[0],
    );
    expect(opened).toEqual([11]);
    expect(screen.getByText(/Another account/)).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /^Open / })[1]).toBeDisabled();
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
      hint: `${id}@example.test`,
      icon: null,
      iconColor: null,
      quota: null,
    },
  });
  const state = (used: string) =>
    ({
      problems: [],
      feedback: "Restart Codex",
      apps: [
        {
          app: "codex",
          name: "Codex",
          attention: null,
          rows: ["card-a", "card-b"].map((id) => row(id, id === used)),
        },
      ],
    }) as unknown as TrayPanelState;
  const open = async (used: string, more?: Partial<PlusState>) => {
    calls.set("plus_state", () => plus(more));
    calls.set("tray_panel_state", () => state(used));
    const shown = await trayPanelApi.state();
    // That line belongs to the original, it is cleared once it was seen.
    expect(shown.feedback).toBe("Restart Codex");
    return {
      badge: shown.apps[0].attention,
      hints: shown.apps[0].rows.map((r) => r.provider?.hint),
    };
  };
  const keep = [advice({ kind: "keep" })];

  it("names the account to change to and marks its row", async () => {
    expect(await open("card-a")).toEqual({
      badge: "Use card-b",
      hints: ["card-a@example.test", "Use now · card-b@example.test"],
    });
  });

  it("says nothing while the right one is in use", async () => {
    const { badge, hints } = await open("card-b", { advice: keep });
    expect(badge).toBeNull();
    expect(hints[1]).toBe("card-b@example.test");
  });

  it("says when the first account is back when all are used up", async () => {
    const { badge } = await open("card-a", {
      advice: [advice({ kind: "wait", backAt: SOON })],
    });
    expect(badge).toMatch(/^Back [A-Z][a-z]{2} /);
  });

  it("adds a reset that is on its way, and only that", async () => {
    const coming = { advice: keep, news: [news({ next })] };
    expect((await open("card-b", coming)).badge).toMatch(/^Reset by /);
    const late = news({ next: { ...next, overdue: true } });
    const over = news({ last: { ...notice(), state: "arrived" } });
    for (const quiet of [late, over, news({ service: "agy", next })]) {
      const more = { advice: keep, news: [quiet] };
      expect((await open("card-b", more)).badge).toBeNull();
    }
  });

  it("still opens when the additions fail", async () => {
    calls.delete("plus_state");
    calls.set("tray_panel_state", () => state("card-a"));
    expect((await trayPanelApi.state()).apps[0].attention).toBeNull();
  });

  it("leaves the badge to the original while it needs it", async () => {
    const shown = state("card-a");
    shown.apps[0].attention = "needs attention";
    calls.set("tray_panel_state", () => shown);
    expect((await trayPanelApi.state()).apps[0].attention).toBe(
      "needs attention",
    );
  });
});
