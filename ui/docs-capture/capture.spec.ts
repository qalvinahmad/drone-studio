// Screenshots and the demo video for the README. Run with
// scripts/capture-docs.sh, which also turns the video into docs/images/demo.gif.
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { copyFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const out = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'docs', 'images');
mkdirSync(out, { recursive: true });

async function ready(page: Page) {
  await page.goto('/');
  await expect(page.locator('.chip')).toContainText('Aman', { timeout: 60_000 });
}

/** Jumps 3 s into the n-th formation (a "hold" block on the timeline). */
async function formation(page: Page, n: number) {
  await page.locator('.timeline .block.hold').nth(n).click();
  for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
  await page.waitForTimeout(1500);
}

async function live(request: APIRequestContext, body: object) {
  const r = await request.post('/api/live', { data: body });
  return r.ok();
}

test('studio', async ({ page }) => {
  await ready(page);
  await formation(page, 2);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: join(out, 'studio.png') });
});

test('ai', async ({ page }) => {
  await ready(page);
  await formation(page, 1);
  await page.getByRole('textbox', { name: 'Permintaan untuk AI' }).focus();
  const png = await page.evaluate(async () => {
    const c = document.createElement('canvas');
    c.width = 240; c.height = 160;
    const g = c.getContext('2d')!;
    g.fillStyle = '#0b1130'; g.fillRect(0, 0, 240, 160);
    g.fillStyle = '#ffcc33';
    for (let i = 0; i < 5; i++) {
      const a = (i / 5) * Math.PI * 2 - Math.PI / 2;
      g.beginPath(); g.arc(120 + Math.cos(a) * 50, 80 + Math.sin(a) * 50, 12, 0, Math.PI * 2); g.fill();
    }
    return c.toDataURL('image/png').split(',')[1];
  });
  await page.locator('.ai input[type=file]').setInputFiles({ name: 'sketch.png', mimeType: 'image/png', buffer: Buffer.from(png, 'base64') });
  await page.getByRole('textbox', { name: 'Permintaan untuk AI' }).fill('Tambah cincin emas dan babak dari gambar ini');
  await page.getByRole('button', { name: 'Kirim' }).click();
  await expect(page.locator('.ai-reply')).toBeVisible({ timeout: 30_000 });
  await page.waitForTimeout(1200);
  await page.screenshot({ path: join(out, 'ai.png') });
  // The AI's edit is one undo step; keep the demo show unchanged for the rest.
  await page.getByRole('button', { name: 'Urungkan' }).click();
  await expect(page.locator('.saved')).toHaveText('Tersimpan', { timeout: 30_000 });
});

test('operator', async ({ page, request }) => {
  await ready(page);
  await page.getByRole('button', { name: 'Muat ke Operator' }).click();
  await expect(page.getByRole('img', { name: 'Posisi armada langsung' })).toBeVisible();
  // The built-in simulated fleet, through every readiness stage.
  await live(request, { cmd: 'approveVenue', ok: true });
  await expect.poll(() => live(request, { cmd: 'upload' }), { timeout: 60_000, intervals: [1000] }).toBe(true);
  for (const id of ['area', 'permit', 'weather', 'radio', 'hardware', 'crew']) {
    await expect.poll(() => live(request, { cmd: 'check', id, ok: true }), { timeout: 60_000, intervals: [1000] }).toBe(true);
  }
  await expect.poll(() => live(request, { cmd: 'authorize', ok: true }), { timeout: 90_000, intervals: [1000] }).toBe(true);
  await expect.poll(() => live(request, { cmd: 'start', countdown: 3 }), { timeout: 30_000, intervals: [1000] }).toBe(true);
  await page.waitForTimeout(40_000);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: join(out, 'operator.png') });
  await live(request, { cmd: 'land', units: null });
});

test('viewer', async ({ page }) => {
  await ready(page);
  await formation(page, 3);
  await page.getByRole('button', { name: 'Viewer', exact: true }).click();
  await page.waitForTimeout(2500);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: join(out, 'viewer.png') });
});

test('demo', async ({ browser, baseURL }) => {
  const size = { width: 1200, height: 750 };
  const ctx = await browser.newContext({ baseURL, viewport: size, colorScheme: 'dark', recordVideo: { dir: join(out, '.video'), size } });
  const page = await ctx.newPage();
  const recording = Date.now();
  await ready(page);
  await formation(page, 1);
  await page.mouse.move(0, 0);
  await page.getByRole('combobox', { name: 'Kecepatan putar' }).selectOption('2');
  await page.getByRole('button', { name: 'Putar' }).click();
  // Seconds of loading at the head of the recording, trimmed off by the script.
  writeFileSync(join(out, 'demo.start'), String((Date.now() - recording) / 1000));
  await page.waitForTimeout(16_000);
  const video = page.video()!;
  await ctx.close();
  copyFileSync(await video.path(), join(out, 'demo.webm'));
});
