import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `jadpo dev` serves the API on port 3000. The page calls it through
// Vite's own origin at /api, so it is a same-origin call and needs no
// `allowed_origins:`.
const api = "http://localhost:3000";

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      "/api": {
        target: api,
        rewrite: (path) => path.replace(/^\/api/, ""),
      },
    },
  },
});
