import { defineConfig } from 'vite';

export default defineConfig({
  base: './',
  // hls.js is already isolated in a dynamic-import chunk slightly above Vite's 500 kB default.
  build: { target: 'chrome105', chunkSizeWarningLimit: 600 },
});
