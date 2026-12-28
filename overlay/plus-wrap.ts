import path from "node:path";
import type { Plugin } from "vite";

/**
 * The modules CC Switch Plus extends. Every import of the original gets the wrapper from
 * src/plus instead. The wrapper itself imports the original, and TypeScript checks it against
 * the original's types, so a change upstream stops the build instead of breaking the app.
 */
export const WRAPPED: Record<string, string> = {
  "components/settings/auth/ManagedAccountsGroup.tsx":
    "plus/ManagedAccountsGroup.tsx",
  "components/providers/ProviderCard.tsx": "plus/ProviderCard.tsx",
  "tray-panel/api.ts": "plus/trayPanelApi.ts",
};

const src = path.resolve(__dirname, "src").replace(/\\/g, "/");
const plain = (id: string) => id.replace(/\\/g, "/").replace(/\?.*$/, "");

export function plusWrap(): Plugin {
  const wrappers = new Map(
    Object.entries(WRAPPED).map(([original, wrapper]) => [
      `${src}/${original}`,
      `${src}/${wrapper}`,
    ]),
  );
  const used = new Set<string>();
  return {
    name: "cc-switch-plus",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (!importer || plain(importer).startsWith(`${src}/plus/`)) return null;
      const found = await this.resolve(source, importer, {
        ...options,
        skipSelf: true,
      });
      const wrapper = found && wrappers.get(plain(found.id));
      if (!wrapper) return found;
      used.add(wrapper);
      return wrapper;
    },
    /** An original that was moved or renamed would silently lose its addition. */
    generateBundle() {
      const missing = [...wrappers.values()].filter((id) => !used.has(id));
      if (missing.length > 0) {
        this.error(`Nothing uses these additions: ${missing.join(", ")}`);
      }
    },
  };
}
