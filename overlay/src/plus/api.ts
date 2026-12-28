import { invoke } from "@tauri-apps/api/core";
import {
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import type { AppId } from "@/lib/api/types";
import type { SubscriptionQuota } from "@/types/subscription";

export type Service = "codex" | "claude" | "agy";

export interface Advice {
  service: Service;
  accountId: string;
  login: string;
  /** Unix seconds. Set when every account is used up and this one is back first. */
  backAt: number | null;
  weeklyLeft: number | null;
  weeklyResetsAt: number | null;
  /** Cards bound to the account */
  providers: { app: AppId; id: string }[];
}

export interface PlusState {
  advice: Advice[];
  earlyResets: { service: Service; accountId: string; at: number }[];
  codexQuotas: Record<string, SubscriptionQuota>;
  claudeQuotas: Record<string, SubscriptionQuota>;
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

/** Limits read in the background replace older ones on the page. They never start a request. */
function share(client: QueryClient, state: PlusState) {
  const all = [
    ["codex_oauth", state.codexQuotas],
    ["claude_official", state.claudeQuotas],
  ] as const;
  for (const [provider, quotas] of all) {
    for (const [id, quota] of Object.entries(quotas)) {
      const key = [provider, "quota", id];
      const shown = client.getQueryData<SubscriptionQuota>(key);
      const at = quota.queriedAt ?? 0;
      if (shown && at > (shown.queriedAt ?? 0)) {
        client.setQueryData(key, { ...shown, ...quota }, { updatedAt: at });
      }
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

const clock = (seconds: number) =>
  new Date(seconds * 1000).toLocaleString("en-US", {
    weekday: "short",
    hour: "numeric",
    minute: "2-digit",
  });

export function adviceLabel(advice: Advice) {
  return advice.backAt === null
    ? "Use now"
    : `Next · back ${clock(advice.backAt)}`;
}

/** Why this account, in one line. */
export function adviceReason(advice: Advice) {
  if (advice.backAt !== null) {
    return "Every account is used up. This one is back first.";
  }
  if (advice.weeklyLeft === null) return "Ready to use.";
  const left = `${Math.floor(advice.weeklyLeft)}% left this week`;
  return advice.weeklyResetsAt === null
    ? left
    : `${left}, resets ${clock(advice.weeklyResetsAt)}. Use it before the others.`;
}

export const earlyResetLabel = (at: number) => `Reset early ${clock(at)}`;
