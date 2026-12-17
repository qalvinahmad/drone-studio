import { defineConfig } from '@playwright/test';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Captures the screenshots and the demo GIF in docs/images (see
// scripts/capture-docs.sh). Same setup as the end-to-end tests: the release
// binary, and the AI pointed at a local mock of the Messages API, so no key
// and no cost.
const data = join(tmpdir(), `ds-docs-${process.pid}`);
const app = 7830;
const mock = 7831;

export default defineConfig({
  testDir: 'docs-capture',
  timeout: 180_000,
  workers: 1,
  reporter: 'list',
  use: { baseURL: `http://127.0.0.1:${app}`, channel: 'chrome', viewport: { width: 1440, height: 900 }, colorScheme: 'dark' },
  webServer: [
    { command: `node e2e/mock-api.mjs ${mock}`, port: mock, reuseExistingServer: false },
    {
      command: `rm -rf "${data}" && exec ../target/release/drone-studio --headless --port ${app} --data "${data}"`,
      port: app,
      reuseExistingServer: false,
      env: {
        ANTHROPIC_API_KEY: 'test-key-local-mock',
        DRONE_STUDIO_API_URL: `http://127.0.0.1:${mock}`,
        ANTHROPIC_AUTH_TOKEN: '',
        ANTHROPIC_BASE_URL: '',
      },
    },
  ],
});
