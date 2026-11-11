// Serves the real ui/ with the Tauri modules replaced by in-memory fakes, so the page can be driven
// in any browser without the app. Dev only: nothing here is part of the build.
//
//   pnpm harness      then open  http://localhost:1430/harness/run.html?suite=checks
//                                http://localhost:1430/harness/run.html?suite=recording

import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const here = (p) => fileURLToPath(new URL(p, import.meta.url));

// `?record=1` on the recording suite posts the result here, to become the expected one.
const record = {
  name: 'harness-record',
  configureServer(server) {
    server.middlewares.use('/__record', (req, res) => {
      let body = '';
      req.on('data', (c) => (body += c));
      req.on('end', () => {
        writeFileSync(here('expected.json'), body);
        res.end('ok');
      });
    });
  },
};

export default {
  root: here('..'),
  base: './',
  clearScreen: false,
  cacheDir: here('../../node_modules/.vite-harness'),
  plugins: [record],
  resolve: {
    alias: {
      '@tauri-apps/api/core': here('mock-core.js'),
      '@tauri-apps/api/event': here('mock-event.js'),
      '@tauri-apps/plugin-dialog': here('mock-dialog.js'),
      '@tauri-apps/plugin-opener': here('mock-opener.js'),
    },
  },
  // writing expected.json must not reload the page that is writing it
  server: { port: 1430, strictPort: true, watch: { ignored: ['**/harness/expected.json'] } },
};
