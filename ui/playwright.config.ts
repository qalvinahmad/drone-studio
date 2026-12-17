import { defineConfig } from '@playwright/test';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Uji ujung ke ujung terhadap biner rilis (bangun dulu: `cargo build --release`).
// AI diarahkan ke tiruan Messages API lokal; tidak ada kunci atau biaya sungguhan.
const data = join(tmpdir(), `ds-e2e-${process.pid}`);
const app = 7820;
const mock = 7821;

export default defineConfig({
  testDir: 'e2e',
  timeout: 60_000,
  workers: 1,
  use: { baseURL: `http://127.0.0.1:${app}`, channel: 'chrome', viewport: { width: 1440, height: 900 } },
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
