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

export interface AnnouncedReset {
  service: Service;
  /**
   * expected: the next one, there by `at`. The others are about the last one.
   * due: should have been there, but no account shows it. announced: was there
   * around `at` according to its post. arrived: seen on the accounts.
   * saved: to be used when wanted, until `at`.
   */
  kind: "expected" | "due" | "announced" | "arrived" | "saved";
  at?: number;
  url: string;
  /** Wording of the post */
  text: string;
  source: keyof typeof SOURCES;
}

export interface PlusState {
  advice: Advice[];
  earlyResets: { service: Service; accountId: string; at: number }[];
  /** Per service: the next one, the last one, a saved one. Each only if there is one. */
  announced: AnnouncedReset[];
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

export function usePlusState() {
  const client = useQueryClient();
  return useQuery({
    queryKey: ["plus", "state"],
    queryFn: async () => {
      const state = await plusApi.state();
      share(client, state);
      return state;
    },
    staleTime: 15_000,
    refetchInterval: 20_000,
    retry: false,
  }).data;
}

export const clock = (seconds: number) =>
  new Date(seconds * 1000).toLocaleString("en-US", {
    weekday: "short",
    hour: "numeric",
    minute: "2-digit",
  });

function week({ weekly }: Advice) {
  if (!weekly) return "";
  const left = ` ${Math.floor(weekly.left)}% of the week left`;
  return weekly.resetsAt === undefined
    ? `${left}.`
    : `${left}, until ${clock(weekly.resetsAt)}.`;
}

/** The one badge of the additions, the same everywhere. */
export function adviceChip(advice: Advice): CardChip {
  const key = "plus";
  switch (advice.kind) {
    case "use":
      return {
        key,
        label: "Use now",
        title: `Best account to go on with.${week(advice)}`,
        tone: "success",
      };
    case "keep":
      return {
        key,
        label: "In use",
        title: `Enough left, no need to switch.${week(advice)}`,
        tone: "outline",
      };
    case "wait":
      return {
        key,
        label: `Back first · ${clock(advice.backAt ?? 0)}`,
        title: "Every account is used up. This one is back first.",
        tone: "outline",
      };
  }
}

export function resetLabel({ kind, at }: AnnouncedReset) {
  const time = at === undefined ? "" : clock(at);
  switch (kind) {
    case "expected":
      return `Next reset by ${time}`;
    case "due":
      return `Last reset was due ${time}, not seen on your accounts yet`;
    case "announced":
      return `Last reset around ${time}`;
    case "arrived":
      return `Last reset ${time}, seen on your accounts`;
    case "saved":
      return time
        ? `Saved reset announced, use it by ${time}`
        : "Saved reset announced";
  }
}

export const earlyResetLabel = (at: number) => `Reset early ${clock(at)}`;
