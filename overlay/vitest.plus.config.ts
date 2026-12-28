import { mergeConfig } from "vitest/config";
import base from "./vitest.config";
import { plusWrap } from "./plus-wrap";

export default mergeConfig(base, {
  plugins: [plusWrap()],
  test: { setupFiles: ["./tests/plus/setup.ts"] },
});
