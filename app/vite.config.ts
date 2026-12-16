/// <reference types="vitest/config" />
// the UI's dev server and build. Tauri loads the dev server (src-tauri/tauri.conf.json: devUrl)
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Tauri's error output stays on screen
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // the Rust side rebuilds itself
    watch: { ignored: ["**/src-tauri/**"] },
  },
  test: {
    environment: "node",
  },
});
