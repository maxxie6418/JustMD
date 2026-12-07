import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";
import { prepareMiSans } from "./scripts/prepare-misans.mjs";

export default defineConfig(async () => {
  await prepareMiSans(fileURLToPath(new URL("./public/fonts/", import.meta.url)));
  return {
    server: {
      host: "127.0.0.1",
      port: 1420,
      strictPort: true,
      watch: {
        ignored: ["**/target/**", "**/src-tauri/**", "**/crates/**"],
      },
    },
  };
});
