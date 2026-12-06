import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig(({ mode }) => {
  const bridgeOrigin = process.env.VITE_BRIDGE_ORIGIN;
  return {
    plugins: [react()],
    build: {
      target: "es2022",
      sourcemap: mode === "development",
    },
    worker: {
      format: "es",
    },
    ...(bridgeOrigin
      ? {
          server: {
            proxy: {
              "/api": {
                target: bridgeOrigin,
                changeOrigin: false,
              },
            },
          },
        }
      : {}),
  };
});
