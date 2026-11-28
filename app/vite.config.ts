import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed port and no clearing of the terminal.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: {
    target: "es2022",
    sourcemap: false,
    chunkSizeWarningLimit: 1200,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes("node_modules/react") || id.includes("node_modules/react-dom")) return "react-vendor";
          if (id.includes("node_modules/motion") || id.includes("node_modules/framer-motion")) return "motion-vendor";
          if (id.includes("node_modules/@tanstack")) return "table-vendor";
          if (id.includes("node_modules/@tauri-apps")) return "tauri-vendor";
          return undefined;
        },
      },
    },
  },
  test: { environment: "node" },
});
