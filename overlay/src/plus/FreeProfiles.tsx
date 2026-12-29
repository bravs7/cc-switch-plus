import { useMutation, useQuery } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { toast } from "@/lib/toast";
import { extractErrorMessage } from "@/utils/errorUtils";
import { plusApi, type FreeProfile } from "./api";
import { ExtraRow } from "./ExtraRow";

/** The portable Claude desktop profiles with Free accounts, below the Claude accounts. */
export function FreeProfiles() {
  const { data, refetch } = useQuery({
    queryKey: ["plus", "free_profiles"],
    queryFn: plusApi.freeProfiles,
    refetchInterval: 30_000,
    retry: false,
  });
  const refresh = useMutation({ mutationFn: () => refetch() });
  return data?.map((profile) => (
    <Row
      key={profile.number}
      profile={profile}
      loading={refresh.isPending}
      onRefresh={() => refresh.mutate()}
    />
  ));
}

function Row({
  profile,
  loading,
  onRefresh,
}: {
  profile: FreeProfile;
  loading: boolean;
  onRefresh: () => void;
}) {
  const open = useMutation({
    mutationFn: () => plusApi.openFreeProfile(profile.number),
    onSuccess: onRefresh,
    onError: (error) => {
      toast.error(extractErrorMessage(error) || String(error));
    },
  });
  const login = profile.login ?? `Profile ${profile.number}`;
  const action = profile.running ? "Show" : "Open";
  const status = profile.problem ?? (profile.running ? "Open" : "Closed");
  return (
    <ExtraRow
      login={login}
      badge="Free"
      details={`Desktop profile ${profile.number} · ${status}`}
      quota={profile.quota}
      empty={profile.problem ? "—" : "Limits appear after a chat"}
      loading={loading}
      onRefresh={onRefresh}
      action={
        <Button
          type="button"
          variant="neutral"
          size="compact"
          aria-label={`${action} ${login}`}
          disabled={Boolean(profile.problem) || open.isPending}
          onClick={() => open.mutate()}
        >
          {action}
        </Button>
      }
    />
  );
}
