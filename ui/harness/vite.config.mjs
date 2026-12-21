// Serves the real ui/ with the Tauri modules replaced by in-memory fakes, so the page can be driven
// in any browser without the app. Dev only: nothing here is part of the build.
//
//   pnpm harness      then open  http://localhost:1430/harness/run.html?suite=checks
//                                http://localhost:1430/harness/run.html?suite=recording

import { writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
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

// the fonts installed here, asked of macOS the way the app asks (src-tauri/src/fonts.rs); none elsewhere
const systemFonts = {
  name: 'harness-system-fonts',
  configureServer(server) {
    let fonts = null;
    server.middlewares.use('/__system-fonts', (req, res) => {
      if (fonts === null) {
        try {
          const out = execFileSync('osascript', ['-l', 'JavaScript', '-e', 'ObjC.import("AppKit"); JSON.stringify(ObjC.deepUnwrap($.NSFontManager.sharedFontManager.availableFontFamilies))'], { encoding: 'utf8' });
          fonts = [...new Set(JSON.parse(out).filter((f) => !f.startsWith('.')))].sort();
        } catch {
          fonts = [];
        }
      }
      res.setHeader('Content-Type', 'application/json');
      res.end(JSON.stringify(fonts));
    });
  },
};

export default {
  root: here('..'),
  base: './',
  clearScreen: false,
  cacheDir: here('../../node_modules/.vite-harness'),
  plugins: [record, systemFonts],
  resolve: {
    alias: {
      '@tauri-apps/api/core': here('mock-core.js'),
      '@tauri-apps/api/event': here('mock-event.js'),
      '@tauri-apps/api/window': here('mock-window.js'),
      '@tauri-apps/plugin-dialog': here('mock-dialog.js'),
    },
  },
  // writing expected.json must not reload the page that is writing it
  server: { port: 1430, strictPort: true, watch: { ignored: ['**/harness/expected.json'] } },
};
