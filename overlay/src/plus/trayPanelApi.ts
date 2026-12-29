import {
  trayPanelApi as original,
  type PanelApp,
  type TrayPanelState,
} from "@/tray-panel/api";
import { clock, plusApi, type Advice, type PlusState } from "./api";

export * from "@/tray-panel/api";

/** Rows of cards end with ":" and the id of their provider. */
const cardsOf = (app: PanelApp, { cards }: Advice) =>
  app.rows.filter(({ kind, id }) =>
    cards.some(
      (card) =>
        kind === "provider" &&
        card.app === app.app &&
        id.endsWith(`:${card.id}`),
    ),
  );

/**
 * Marks the card to go on with, names it at the top and adds a reset that is on its way.
 * Quiet while nothing is to be done.
 */
export function withPlus(
  state: TrayPanelState,
  plus: Pick<PlusState, "advice" | "announced">,
): TrayPanelState {
  const lines: string[] = [];
  const apps = state.apps.map((app) => {
    const advice = plus.advice.find((item) => item.service === app.app);
    if (!advice || advice.kind === "keep") return app;
    const cards = cardsOf(app, advice);
    const name = cards[0]?.provider?.name ?? advice.login;
    if (advice.kind === "wait") {
      const back = clock(advice.backAt ?? 0);
      lines.push(`${app.name} is used up. Back first: ${name}, ${back}`);
      return app;
    }
    lines.push(`Use now: ${app.name} ${name}`);
    const rows = app.rows.map((row) =>
      row.provider && cards.includes(row)
        ? { ...row, provider: { ...row.provider, hint: "Use now" } }
        : row,
    );
    return { ...app, rows };
  });
  for (const reset of plus.announced) {
    const app = apps.find((item) => item.app === reset.service);
    if (app && reset.kind === "expected") {
      lines.push(`${app.name} reset by ${clock(reset.at ?? 0)}`);
    }
  }
  const feedback = [state.feedback, ...lines].filter(Boolean).join(" · ");
  return { ...state, apps, feedback: feedback || null };
}

export const trayPanelApi: typeof original = {
  ...original,
  state: async () => {
    const [state, plus] = await Promise.all([
      original.state(),
      plusApi.state().catch(() => null),
    ]);
    return plus ? withPlus(state, plus) : state;
  },
};
