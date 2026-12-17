import { expect, test, type Page } from '@playwright/test';

const scenes = (page: Page) => page.locator('.scenes li b');

test.beforeEach(async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('.chip')).toContainText('Aman', { timeout: 30_000 });
});

test('Studio memuat demo dengan HUD dan pratinjau 3D', async ({ page }) => {
  await expect(page.getByRole('img', { name: 'Pratinjau 3D pertunjukan' })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Kinerja tampilan' })).toContainText('drone');
  await expect(page.getByRole('region', { name: 'Lampu berikutnya' })).toBeVisible();
  expect(await scenes(page).count()).toBeGreaterThan(2);
});

test('Suntingan tersimpan, dihitung ulang, dan bisa diurungkan', async ({ page }) => {
  const before = await scenes(page).count();
  await page.getByRole('button', { name: 'Tambah' }).click();
  await expect(scenes(page)).toHaveCount(before + 1);
  await expect(page.locator('.saved')).toHaveText('Tersimpan', { timeout: 30_000 });
  await page.getByRole('button', { name: 'Urungkan' }).click();
  await expect(scenes(page)).toHaveCount(before);
  await expect(page.locator('.saved')).toHaveText('Tersimpan', { timeout: 30_000 });
});

test('Pil AI melebar jadi keranjang, menjalankan alat, dan perubahannya bisa diurungkan', async ({ page }) => {
  const pill = page.locator('.ai-pill');
  const narrow = (await pill.boundingBox())!.width;
  await page.getByRole('textbox', { name: 'Permintaan untuk AI' }).focus();
  await expect.poll(async () => (await pill.boundingBox())!.width).toBeGreaterThan(narrow + 200);
  await expect(page.locator('.ai-drop')).toBeVisible();

  const png = await page.evaluate(async () => {
    const c = document.createElement('canvas');
    c.width = 200; c.height = 120;
    const g = c.getContext('2d')!;
    g.fillStyle = '#ffb000'; g.fillRect(40, 20, 120, 80);
    return c.toDataURL('image/png').split(',')[1];
  });
  await page.locator('.ai input[type=file]').setInputFiles({ name: 'kotak.png', mimeType: 'image/png', buffer: Buffer.from(png, 'base64') });
  await expect(page.locator('.ai-basket figure')).toHaveCount(1);

  const before = await scenes(page).count();
  await page.getByRole('textbox', { name: 'Permintaan untuk AI' }).fill('Tambah cincin emas dan babak dari gambar ini');
  await page.getByRole('button', { name: 'Kirim' }).click();
  await expect(page.locator('.ai-reply')).toContainText('Cincin emas ditambahkan', { timeout: 30_000 });
  await expect(page.locator('.ai-steps li')).toHaveCount(2);
  await expect(page.locator('.ai-steps')).not.toContainText('gagal');
  await expect(scenes(page)).toHaveCount(before + 2);
  await expect(scenes(page).nth(1)).toHaveText('Cincin emas');

  await page.getByRole('button', { name: 'Urungkan' }).click();
  await expect(scenes(page)).toHaveCount(before);
});

test('Perubahan dari klien MCP muncul di Studio tanpa memuat ulang', async ({ page, request }) => {
  const before = await scenes(page).count();
  const r = await request.post('/mcp', {
    data: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'add_scene', arguments: { scene: { name: 'Dari MCP', shape: { type: 'star', fill: true } } } } },
  });
  const body = await r.json();
  expect(body.result.isError).toBe(false);
  expect(JSON.parse(body.result.content[0].text).safe).toBe(true);
  await expect(scenes(page)).toHaveCount(before + 1, { timeout: 10_000 });
  await expect(scenes(page).last()).toHaveText('Dari MCP');
});

test('MCP tidak punya alat terbang dan menolak situs lain', async ({ request }) => {
  const list = await (await request.post('/mcp', { data: { jsonrpc: '2.0', id: 1, method: 'tools/list' } })).json();
  const names: string[] = list.result.tools.map((t: { name: string }) => t.name);
  expect(names).toContain('add_scene');
  for (const bad of ['launch', 'takeoff', 'land', 'arm', 'start', 'command']) expect(names).not.toContain(bad);
  const evil = await request.post('/mcp', { headers: { origin: 'http://evil.example' }, data: { jsonrpc: '2.0', id: 2, method: 'ping' } });
  expect(evil.status()).toBe(403);
});

test('Operator menampilkan tahapan setelah pertunjukan dimuat', async ({ page }) => {
  await page.getByRole('button', { name: 'Muat ke Operator' }).click();
  await expect(page.getByRole('button', { name: 'Operator' })).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('img', { name: 'Posisi armada langsung' })).toBeVisible();
  await expect(page.locator('.ai-pill')).toBeVisible();
});
