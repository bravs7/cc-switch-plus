import { invoke } from "@tauri-apps/api/core";
import {
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import type { CardChip } from "@/components/providers/presentation";
import type { AppId } from "@/lib/api/types";
import type { SubscriptionQuota } from "@/types/subscription";

export type Service = "codex" | "claude" | "agy";

export interface Advice {
  service: Service;
  accountId: string;
  login: string;
  /** keep: in use with enough left. wait: all are used up and this one is back first. */
  kind: "keep" | "use" | "wait";
  /** Unix seconds, only for "wait" */
  backAt?: number;
  weekly: { left: number; resetsAt?: number } | null;
  /** Provider cards bound to the account */
  cards: { app: AppId; id: string }[];
}

/** Where the announcements come from, with the page to credit. */
export const SOURCES = {
  "tokenusage.dev": "https://tokenusage.dev/resets",
  "tibosay.com": "https://tibosay.com/",
  "claude-resets.com": "https://claude-resets.com/",
};

/** A public post. */
export interface Notice {
  /** Unix seconds */
  at: number | null;
  url: string;
  /** Wording of the post */
  text: string;
  source: keyof typeof SOURCES;
}

export interface News {
  service: Service;
  /** The lists have answered lately, so nothing found means nothing announced. */
  checked: boolean;
  /** More usage than usual, "Up to 2x", until `at` */
  more: (Notice & { amount: string }) | null;
  /** The next reset, there by `at`. Overdue: no account has shown it yet. */
  next: (Notice & { overdue: boolean }) | null;
  /**
   * arrived: seen on the accounts. around: according to its post.
   * expired: a saved one that can no longer be used.
   */
  last: (Notice & { state: "arrived" | "around" | "expired" }) | null;
  /** A new saved reset, to be used by `at` if that is known */
  saved: Notice | null;
}

export interface PlusState {
  advice: Advice[];
  earlyResets: { service: Service; accountId: string; at: number }[];
  /** One entry per service with accounts. None while limits are only read by hand. */
  news: News[];
  quotas: { service: Service; accountId: string; quota: SubscriptionQuota }[];
}

export interface FreeProfile {
  number: number;
  login: string | null;
  running: boolean;
  problem: string | null;
  quota: SubscriptionQuota | null;
}

export const plusApi = {
  state: () => invoke<PlusState>("plus_state"),
  freeProfiles: () => invoke<FreeProfile[]>("plus_free_profiles"),
  openFreeProfile: (number: number) =>
    invoke<void>("plus_open_free_profile", { number }),
};

/** The names CC Switch keeps the limits under. Antigravity reads its own. */
const PROVIDERS: Partial<Record<Service, string>> = {
  codex: "codex_oauth",
  claude: "claude_official",
};

/** Limits read in the background replace older ones on the page. They never start a request. */
function share(client: QueryClient, { quotas }: PlusState) {
  for (const { service, accountId, quota } of quotas) {
    const key = [PROVIDERS[service], "quota", accountId];
    const shown = client.getQueryData<SubscriptionQuota>(key);
    const at = quota.queriedAt ?? 0;
    if (shown && at > (shown.queriedAt ?? 0)) {
      client.setQueryData(key, { ...shown, ...quota }, { updatedAt: at });
    }
  }
}

/** `select`: the part a component shows, so it is only drawn again when that changes. */
export function usePlusState<T = PlusState>(select?: (state: PlusState) => T) {
  const client = useQueryClient();
  return useQuery({
    queryKey: ["plus", "state"],
    queryFn: async () => {
      const state = await plusApi.state();
      share(client, state);
      return state;
    },
    select,
    staleTime: 5_000,
    refetchInterval: 20_000,
    retry: false,
  }).data;
}

/** A weekday says nothing about a time that is a week away. */
export function when(seconds: number) {
  const near = Math.abs(seconds * 1000 - Date.now()) < 6 * 86_400_000;
  return new Date(seconds * 1000).toLocaleString("en-US", {
    ...(near ? { weekday: "short" } : { month: "short", day: "numeric" }),
    hour: "numeric",
    minute: "2-digit",
  });
}

function left({ weekly }: Advice) {
  if (!weekly) return "";
  const end =
    weekly.resetsAt === undefined ? "" : ` until ${when(weekly.resetsAt)}`;
  return ` ${Math.round(weekly.left)}% left${end}.`;
}

/** The one badge of the additions, the same everywhere. */
export function adviceChip(advice: Advice): CardChip {
  const key = "plus";
  switch (advice.kind) {
    case "use":
      return {
        key,
        label: "Use now",
        title: `Best account to use next.${left(advice)}`,
        tone: "success",
      };
    case "keep":
      return {
        key,
        label: "In use",
        title: `Enough left, no need to switch.${left(advice)}`,
        tone: "outline",
      };
    case "wait":
      return {
        key,
        label: `Back first · ${when(advice.backAt ?? 0)}`,
        title: "Every account is used up. This one is back first.",
        tone: "outline",
      };
  }
}
