import {
  trayPanelApi as original,
  type PanelApp,
  type TrayPanelState,
} from "@/tray-panel/api";
import { plusApi, type Advice } from "./api";

export * from "@/tray-panel/api";

/** Rows of cards end with ":" and the id of their provider. */
const cardsOf = (app: PanelApp, advice: Advice) =>
  app.rows.filter(
    (row) =>
      row.kind === "provider" &&
      advice.providers.some(
        (card) => card.app === app.app && row.id.endsWith(`:${card.id}`),
      ),
  );

/** Marks the card to use now and names it at the top while another one is in use. */
export function withAdvice(
  state: TrayPanelState,
  advice: Advice[],
): TrayPanelState {
  const names: string[] = [];
  const apps = state.apps.map((app) => {
    const next = advice.find(
      (item) => item.service === app.app && item.backAt === null,
    );
    if (!next) return app;
    const cards = cardsOf(app, next);
    if (!cards.some((row) => row.checked)) {
      names.push(`${app.name} ${cards[0]?.provider?.name ?? next.login}`);
    }
    return {
      ...app,
      rows: app.rows.map((row) =>
        row.provider && cards.includes(row)
          ? { ...row, provider: { ...row.provider, hint: "Use now" } }
          : row,
      ),
    };
  });
  const line = names.length > 0 ? `Use now: ${names.join(" · ")}` : null;
  const feedback = [state.feedback, line].filter(Boolean).join(" · ");
  return { ...state, apps, feedback: feedback || null };
}

export const trayPanelApi: typeof original = {
  ...original,
  state: async () => {
    const [state, plus] = await Promise.all([
      original.state(),
      plusApi.state().catch(() => null),
    ]);
    return plus ? withAdvice(state, plus.advice) : state;
  },
};
