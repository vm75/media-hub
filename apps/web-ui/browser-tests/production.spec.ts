import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';

const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));

const token = 'a'.repeat(64);

async function signIn(page: Page, secret = token) {
  await page.goto('/');
  await page.getByLabel('Connection label').fill('Test grant');
  await page.getByLabel('Use legacy client token').check();
  await page.getByLabel('Client token', { exact: true }).fill(secret);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
}

test('serves the real application, authenticates events and keeps the grant on tab reload', async ({ page, request }) => {
  const root = await request.get('/');
  expect(root.headers()['content-security-policy']).toContain("script-src 'self'");
  expect((await request.get('/assets/missing.js')).status()).toBe(404);
  const wrongOrigin = await request.get('/api/v1/browser/events', { headers: {
    Origin: 'https://example.invalid', Connection: 'Upgrade', Upgrade: 'websocket',
    'Sec-WebSocket-Version': '13', 'Sec-WebSocket-Key': 'dGhlIHNhbXBsZSBub25jZQ==',
  } });
  expect(wrongOrigin.status()).toBe(403);
  await signIn(page, 'x'.repeat(64));
  await expect(page).toHaveTitle('Media Hub');
  await expect(page.getByRole('heading', { name: 'Connect to Media Hub server' })).toBeVisible();
  await expect(page.getByRole('alert')).toHaveText('Invalid server grant');
  await page.getByLabel('Client token', { exact: true }).fill(token);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.reload();
  await expect(page.getByText('Server connected')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await expect(page.locator('.sidebar-brand strong')).toHaveText('Media Hub');
  await expect(page.locator('.sidebar-brand .brand-version')).toHaveText(`v${version}`);
  await expect(page.locator('.connection .server-version')).toHaveText(`v${version}`);
  expect(await (await request.get('/api/v1/health')).json()).toMatchObject({ version });
  await expect.poll(() => page.locator('.sidebar-brand .brand-logo').evaluate((img: HTMLImageElement) => img.naturalWidth)).toBeGreaterThan(0);
  const iconUrl = await page.locator('link[rel="icon"]').getAttribute('href');
  expect(iconUrl).toMatch(/^\.?\/assets\/logo-.*\.png$/);
  const iconResponse = await request.get(new URL(iconUrl!, page.url()).pathname);
  expect(iconResponse.status()).toBe(200);
  expect(iconResponse.headers()['content-type']).toBe('image/png');
  expect(await page.evaluate(secret => JSON.stringify(localStorage).includes(secret), token)).toBe(false);
  const closeCode = await page.evaluate(async () => {
    const socket = new WebSocket('ws://' + location.host + '/api/v1/browser/events');
    socket.addEventListener('open', () => socket.send(JSON.stringify({ token: 'invalid' })));
    return await new Promise<number>(resolve => socket.addEventListener('close', event => resolve(event.code)));
  });
  expect(closeCode).toBe(1008);

  await page.getByRole('link', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Profile Management' }).click();
  await page.getByRole('button', { name: 'Add profile' }).click();
  await page.getByRole('textbox', { name: 'Profile name', exact: true }).fill('Cinema');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Cinema', { exact: true }).last()).toBeVisible();
  await page.getByRole('button', { name: 'Cinema Switch profile', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Cinema' }).first()).toBeVisible();
});

test('browses real catalogs with mouse and keyboard, then plays and closes a media lease', async ({ page, request }) => {
  await signIn(page, 'b'.repeat(64));
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.getByRole('link', { name: 'Movies' }).click();
  const movie = page.getByRole('button', { name: 'Movie', exact: true });
  await expect(movie).toBeVisible();
  await expect.poll(() => movie.locator('img').evaluate(image => image.naturalWidth)).toBeGreaterThan(0);
  expect((await request.get('/api/v1/browser/artwork?kind=movie&id=7')).status()).toBe(401);
  expect((await request.get('/api/v1/browser/artwork?kind=movie&id=unknown', {
    headers: { Authorization: 'Bearer ' + 'b'.repeat(64) },
  })).status()).toBe(404);
  await page.getByRole('button', { name: /^Sort:/ }).click();
  await page.getByRole('button', { name: 'Last update (newest first)' }).click();
  const pin = page.getByRole('button', { name: 'Pin favourites', exact: true });
  await pin.click();
  await expect(pin).toHaveAttribute('aria-pressed', 'false');
  const searchTrigger = page.getByRole('button', { name: 'Filter movies', exact: true });
  const sort = page.getByRole('button', { name: /^Sort:/ });
  await movie.focus();
  await page.keyboard.press('ArrowUp');
  await expect(sort).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(pin).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(searchTrigger).toBeFocused();
  await searchTrigger.click();
  const search = page.locator('.heading .tools').getByRole('searchbox');
  await expect(search).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Close search', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(search).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(pin).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(movie).toBeFocused();
  await movie.focus();
  await page.keyboard.press('ArrowRight');
  await expect(movie).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Movie', exact: true }).first()).toBeVisible();
  await page.getByRole('button', { name: 'Play movie', exact: true }).click();
  const video = page.locator('video');
  await expect.poll(() => video.evaluate(element => element.currentTime)).toBeGreaterThan(0);
  const stream = new URL(await video.evaluate(element => element.currentSrc));
  expect(stream.pathname).toMatch(/^\/api\/v1\/browser\/stream\/reader\/[a-f0-9]{64}$/);
  const partial = await request.get(stream.pathname, { headers: { Range: 'bytes=0-31' } });
  expect(partial.status()).toBe(206);
  expect(await partial.body()).toHaveLength(32);
  await page.getByRole('button', { name: 'Pause' }).click();
  await expect.poll(() => video.evaluate(element => element.paused)).toBe(true);
  await page.getByRole('button', { name: 'Forward 10 seconds' }).click();
  await expect.poll(() => video.evaluate(element => element.currentTime)).toBeGreaterThan(10);
  const released = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
  await page.goBack();
  await expect(page).toHaveURL(/#details$/);
  expect((await released).ok()).toBe(true);
  expect((await request.get(stream.pathname)).status()).toBe(404);

  await page.getByRole('link', { name: 'TV Shows' }).click();
  await page.getByRole('button', { name: 'Series', exact: true }).click();
  await page.getByRole('button', { name: 'Add to Watch Next', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Remove from Watch Next', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Episode 7', exact: true }).click();
  // Exercise real periodic saves and the actual-playing-time threshold.
  test.setTimeout(90_000);
  const qualified = page.waitForResponse(response => response.request().method() === 'PUT' &&
    /\/api\/v1\/playback\/\d+$/.test(response.url()) && response.request().postDataJSON().played >= 30,
    { timeout: 50_000 });
  await expect.poll(() => video.evaluate(element => element.currentTime)).toBeGreaterThan(1.2);
  const saved = await qualified;
  expect(saved.ok()).toBe(true);
  expect(saved.request().postDataJSON().position).toBeGreaterThan(25);
  const history = await request.get('/api/v1/history?view=resume', { headers: { Authorization: 'Bearer ' + 'b'.repeat(64) } });
  expect(await history.json()).toContainEqual(expect.objectContaining({ item: expect.objectContaining({ kind: 'episode', artwork: expect.stringMatching(/\/poster\.png$/) }) }));
  const episodeReleased = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
  await page.goBack();
  expect((await episodeReleased).ok()).toBe(true);
  await page.getByRole('link', { name: 'Home' }).click();
  const episodeCard = (shelf: string) => page.getByRole('region', { name: shelf }).getByRole('button', { name: /Episode 7/ });
  const resume = episodeCard('Continue Watching');
  const next = episodeCard('Watch Next');
  await expect(resume).toBeVisible();
  await resume.scrollIntoViewIfNeeded();
  await expect.poll(() => resume.locator('img').evaluate(image => image.naturalWidth)).toBeGreaterThan(0);
  await expect(next).toHaveCount(0);
  await resume.click({ button: 'right' });
  const resumeDialog = page.getByRole('dialog');
  await expect(resumeDialog.getByRole('button', { name: 'Go to episode', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Remove from Continue Watching' }).click();
  await expect(resume).toHaveCount(0);
  await expect(next).toBeVisible();
  await next.scrollIntoViewIfNeeded();
  await expect.poll(() => next.locator('img').evaluate(image => image.naturalWidth)).toBeGreaterThan(0);
  await next.click({ button: 'right' });
  await page.getByRole('dialog').getByRole('button', { name: 'Go to episode', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Series', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: /Season 1/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: /^Episode 7\b/ })).toBeFocused();
});

test('browser Back and Forward restore routes and catalog state without adding entries', async ({page}) => {
  await signIn(page, 'b'.repeat(64));
  await expect(page.getByRole('heading', {name:'Home',exact:true})).toBeVisible();
  await expect(page).toHaveURL(/#home$/);
  const startLength = await page.evaluate(()=>history.length);
  await page.getByRole('link',{name:'Movies',exact:true}).click();
  await expect(page).toHaveURL(/#movies$/);
  await page.getByRole('button', { name: 'Pin favourites', exact: true }).click();
  const movie=page.getByRole('button',{name:'Movie',exact:true});
  await movie.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading',{name:'Movie',exact:true}).first()).toBeVisible();
  await expect(page).toHaveURL(/#details$/);
  await page.goBack();
  await expect(page).toHaveURL(/#movies$/);
  await expect(movie).toBeVisible();
  await expect(movie).toBeFocused();
  await expect(page.getByRole('button', { name: 'Pin favourites', exact: true })).toHaveAttribute('aria-pressed', 'false');
  await page.goForward();
  await expect(page.getByRole('heading',{name:'Movie',exact:true}).first()).toBeVisible();
  await page.goBack();
  await page.goBack();
  await expect(page.getByRole('heading',{name:'Home',exact:true})).toBeVisible();
  expect(await page.evaluate(()=>history.length)).toBe(startLength+2);
  await page.goForward();
  await expect(page.getByRole('link',{name:'Movies',exact:true})).toHaveAttribute('aria-current','page');
  await page.getByRole('link',{name:'Search',exact:true}).click();
  await expect(page).toHaveURL(/#search$/);
  // A new navigation from an older entry replaces its forward branch.
  expect(await page.evaluate(()=>history.length)).toBe(startLength+2);
  await page.goBack();
  await expect(page).toHaveURL(/#movies$/);
  await page.goForward();
  await expect(page.getByRole('searchbox')).toBeVisible();
  await page.reload();
  await expect(page.getByRole('heading',{name:'Home',exact:true})).toBeVisible();
  await page.goBack();
  await expect(page.getByRole('heading',{name:'Home',exact:true})).toBeVisible();
});

test('fullscreen live routes return to their source and can be reopened with Forward', async ({ page, request }) => {
  await signIn(page, 'b'.repeat(64));
  await expect(page.getByText('Server connected')).toBeVisible();

  // Seed a qualifying live session without waiting for 30 seconds of playback.
  const headers = { Authorization: 'Bearer ' + 'b'.repeat(64) };
  const started = await request.post('/api/v1/playback', { headers, data: { kind: 'live', id: '1' } });
  expect(started.ok()).toBe(true);
  const { id } = await started.json();
  const lease = '/api/v1/playback/' + id;
  expect((await request.put(lease, { headers, data: { position: 0, duration: 0, played: 30 } })).ok()).toBe(true);
  expect((await request.delete(lease, { headers })).ok()).toBe(true);

  const card = page.getByRole('region', { name: 'Recently Opened Channels' }).getByRole('button', { name: 'News' });
  const overlay = page.locator('.player-overlay');
  await card.click();
  await expect(page).toHaveURL(/#live-tv$/);
  await expect(overlay.getByRole('heading')).toHaveText('News');
  await overlay.getByRole('button', { name: 'Back', exact: true }).click();
  await expect(page).toHaveURL(/#home$/);
  await expect(card).toBeFocused();

  await page.goForward();
  await expect(overlay.getByRole('heading')).toHaveText('News');
  await page.goBack();
  await expect(page).toHaveURL(/#home$/);
  await expect(card).toBeFocused();

  await page.getByRole('link', { name: 'Search', exact: true }).click();
  const search = page.getByRole('searchbox');
  await search.fill('News');
  const result = page.locator('.rows').getByRole('button', { name: /^News/ });
  await result.click();
  await expect(overlay.getByRole('heading')).toHaveText('News');
  await page.keyboard.press('Escape');
  await expect(page).toHaveURL(/#search$/);
  await expect(search).toHaveValue('News');
  await expect(result).toBeFocused();
});

test('live preview expands and returns to the focused row with the same lease', async ({ page, browser, request }) => {
  // Recent Chrome versions advertise native HLS. Exercise that capability
  // even on Chromium builds where native HLS is not available.
  if (process.env.MEDIA_HUB_BROWSER_TEST_FORMAT !== 'webm') {
    await page.addInitScript(() => {
      const original = HTMLMediaElement.prototype.canPlayType;
      HTMLMediaElement.prototype.canPlayType = function (type: string) {
        return type.toLowerCase() === 'application/vnd.apple.mpegurl' ? 'maybe' : original.call(this, type);
      };
    });
  }
  let segment: string | undefined;
  page.on('response', response => { if (response.url().includes('?part=') && response.headers()['content-type'] === 'video/mp2t') segment = response.url(); });
  await signIn(page, 'b'.repeat(64));
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.getByRole('link', { name: 'Live TV' }).click();
  const channel = page.locator('.channel-list').getByRole('button', { name: 'News', exact: true });
  await expect(channel).toBeVisible();
  await expect(page.getByRole('heading', { name: 'All Channels (1)' })).toBeVisible();
  await expect(channel.locator('.channel-number')).toHaveText('012');
  await expect(channel.locator('img')).toHaveClass(/is-loaded/);
  const video = page.locator('video');
  await expect.poll(() => video.evaluate(element => element.currentTime)).toBeGreaterThan(0);
  if (process.env.MEDIA_HUB_BROWSER_TEST_FORMAT !== 'webm') {
    expect(segment).toBeTruthy();
    expect(await video.evaluate(element => element.canPlayType('application/vnd.apple.mpegurl'))).toBe('maybe');
    // hls.js attaches a MediaSource blob rather than the native playlist URL.
    expect(await video.evaluate(element => element.currentSrc)).toMatch(/^blob:/);
  }
  const other = await browser.newPage({ baseURL: new URL(page.url()).origin });
  try {
    await signIn(other, 'b'.repeat(64));
    const concurrent = other.waitForResponse(response => response.url().endsWith('/api/v1/browser/playback'));
    await other.getByRole('link', { name: 'Live TV', exact: true }).click();
    expect((await concurrent).ok()).toBe(true);
    await expect.poll(() => other.locator('video').evaluate(element => element.currentTime)).toBeGreaterThan(0);
    const otherReleased = other.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
    await other.getByRole('link', { name: 'Home', exact: true }).click();
    expect((await otherReleased).ok()).toBe(true);
  } finally {
    await other.context().close();
  }
  const stream = await video.evaluate(element => element.currentSrc);
  const previewControls = page.locator('.live-title');
  await expect(previewControls.getByRole('button', { name: 'Play channel', exact: true })).toBeVisible();
  for (const name of ['Pause', 'Play preview', 'Mute', 'Unmute']) {
    await expect(previewControls.getByRole('button', { name, exact: true })).toHaveCount(0);
  }
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toHaveCount(0);
  await channel.click();
  await expect(previewControls.getByRole('button', { name: 'Play channel', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toHaveCount(0);
  await previewControls.getByRole('button', { name: 'Play channel', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toBeVisible();
  const overlay = page.locator('.player-overlay');
  const unmute = overlay.getByRole('button', { name: 'Unmute', exact: true });
  const mute = overlay.getByRole('button', { name: 'Mute', exact: true });
  if (await video.evaluate(element => element.muted)) {
    await unmute.click();
  }
  await expect.poll(() => video.evaluate(element => element.muted)).toBe(false);
  await mute.click();
  await expect.poll(() => video.evaluate(element => element.muted)).toBe(true);
  await unmute.click();
  await expect.poll(() => video.evaluate(element => element.muted)).toBe(false);
  expect(await video.evaluate(element => element.currentSrc)).toBe(stream);
  await page.keyboard.press('Escape');
  await expect(previewControls.getByRole('button', { name: 'Play channel', exact: true })).toBeFocused();
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toHaveCount(0);
  expect(await video.evaluate(element => element.currentSrc)).toBe(stream);
  const released = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
  await page.getByRole('link', { name: 'Home' }).click();
  expect((await released).ok()).toBe(true);
  if (segment) expect((await request.get(segment)).status()).toBe(404);
});

test('keeps a failed live preview visible until Retry starts a new lease', async ({ page }) => {
  await signIn(page);
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const video = page.locator('.live-preview video');
  await expect.poll(() => video.evaluate(element => element.currentTime)).toBeGreaterThan(0);
  const closed = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
  await video.evaluate(element => {
    element.dispatchEvent(new Event('error'));
    element.dispatchEvent(new Event('pause'));
  });
  expect((await closed).ok()).toBe(true);
  await expect(page.locator('.live-preview .tv-status')).toHaveText(/could not play this stream/);
  const reopened = page.waitForResponse(response => response.request().method() === 'POST' && response.url().endsWith('/api/v1/browser/playback'));
  await page.locator('.live-preview').getByRole('button', { name: 'Retry', exact: true }).click();
  expect((await reopened).ok()).toBe(true);
  await expect.poll(() => video.evaluate(element => element.currentTime)).toBeGreaterThan(0);
  const closedAfterRetry = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  expect((await closedAfterRetry).ok()).toBe(true);
});

test('keeps the catalog navigable on a narrow viewport', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signIn(page);
  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Search' }).click();
  await page.getByRole('searchbox').fill('Movie');
  await expect(page.getByRole('button', { name: /^Movie/ }).last()).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test('mobile browser screens keep top bar titles, menu order, single-row toolbars, Catch-up dates and compact tabs', async ({ page }) => {
  const catchupChannel = { id: 'ch-catchup', kind: 'live', title: 'Catch-up News HD', parent: null, added: null, favorite: false, watched: false, position: 0, catchup: true };
  await page.route('**/api/v1/catchup/channels*', route => route.fulfill({ json: { revision: 'rev1', total: 1, offset: 0, items: [catchupChannel] } }));
  await page.route('**/api/v1/catchup?*', route => route.fulfill({ json: { items: [{ id: 'p1', title: 'Evening Report', start: 1700000000, end: 1700003600 }] } }));
  await page.route('**/api/v1/capabilities*', async route => {
    const res = await route.fetch();
    const data = await res.json();
    await route.fulfill({ response: res, json: { ...data, transfers: true } });
  });
  await page.route('**/api/v1/transfers*', route => route.fulfill({ json: { items: [] } }));

  await page.setViewportSize({ width: 390, height: 844 });
  await signIn(page);
  await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText('Home');
  const homeHeader = await page.evaluate(() => {
    const brand = document.querySelector('.sidebar-brand .brand-title')!.getBoundingClientRect();
    const title = document.querySelector('.sidebar-brand .mobile-page-title')!.getBoundingClientRect();
    const menu = document.querySelector('.sidebar-brand .mobile-menu')!.getBoundingClientRect();
    return { brandRight: brand.right, titleLeft: title.left, titleRight: title.right, menuLeft: menu.left };
  });
  expect(homeHeader.brandRight).toBeLessThanOrEqual(homeHeader.titleLeft + 1);
  expect(homeHeader.titleRight).toBeLessThanOrEqual(homeHeader.menuLeft + 1);

  await page.getByRole('button', { name: 'Open navigation' }).click();
  const navOrder = await page.evaluate(() => {
    const links = Array.from(document.querySelectorAll('.sidebar nav a'));
    const byName = (label: string) => links.find(el => el.textContent?.trim() === label)!.getBoundingClientRect();
    return { live: byName('Live TV'), catchup: byName('Catch-up'), movies: byName('Movies'), search: byName('Search') };
  });
  expect(Math.abs(navOrder.catchup.left - navOrder.live.left)).toBeLessThanOrEqual(4);
  expect(navOrder.catchup.top).toBeGreaterThan(navOrder.live.top);
  expect(navOrder.catchup.top).toBeLessThan(navOrder.movies.top);
  expect(navOrder.search.left).toBeGreaterThan(navOrder.live.right);

  for (const [linkName, expectedTitle, filterName] of [
    ['Live TV', 'Live TV', 'Filter channels'],
    ['Movies', 'Movies', 'Filter movies'],
    ['TV Shows', 'TV Shows', 'Filter TV shows'],
  ] as const) {
    if (!await page.getByRole('button', { name: 'Close navigation' }).isVisible()) {
      await page.getByRole('button', { name: 'Open navigation' }).click();
    }
    await page.getByRole('link', { name: linkName, exact: true }).click();
    await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText(expectedTitle);
    const singleRow = await page.locator('.browse-actions > button').evaluateAll(buttons => {
      const tops = buttons.map(button => button.getBoundingClientRect().top);
      return Math.max(...tops) - Math.min(...tops) < 6;
    });
    expect(singleRow, linkName).toBe(true);
    await expect(page.getByRole('searchbox', { name: filterName })).toHaveCount(0);
    await page.getByRole('button', { name: filterName, exact: true }).click();
    await expect(page.getByRole('searchbox', { name: filterName })).toBeFocused();
    await page.getByRole('button', { name: 'Close search', exact: true }).click();
    await expect(page.getByRole('searchbox', { name: filterName })).toHaveCount(0);
  }

  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Catch-up', exact: true }).click();
  await page.setViewportSize({ width: 360, height: 844 });
  await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText('Catch-up');
  await page.setViewportSize({ width: 320, height: 844 });
  const filter = page.getByRole('button', { name:'Filter channels', exact:true });
  await filter.click();
  const box = page.getByRole('searchbox', { name:'Filter channels' });
  await expect(box).toBeFocused();
  await box.fill('news');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  await expect.poll(async () => await page.locator('.dates').evaluate(container => {
    const buttons = Array.from(container.querySelectorAll('button')).map(el => el.getBoundingClientRect());
    const tops = buttons.map(rect => rect.top);
    return container.scrollWidth <= container.clientWidth + 1 && Math.max(...tops) - Math.min(...tops) < 6 && buttons.length < 9;
  })).toBe(true);
  await page.getByRole('button', { name:'Watch Evening Report' }).click();
  await expect(page.getByRole('button', { name:'Go live', exact:true })).toBeVisible();
  await page.goBack();
  await expect(box).toHaveValue('news');
  await page.getByRole('button', { name:'Close search' }).click();
  await expect(filter).toBeFocused();
  await page.setViewportSize({ width: 520, height: 895 });
  await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText('Live TV / Catch-up');
  await page.setViewportSize({ width: 390, height: 844 });

  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.getByRole('button', { name: 'Movie', exact: true }).click();
  await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText('Movies');
  await expect(page.getByRole('heading', { name: 'Movie', exact: true })).toHaveCount(1);

  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Series', exact: true }).click();
  await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText('TV Shows');
  await expect(page.getByRole('heading', { name: 'Series', exact: true })).toHaveCount(1);
  const showActionsOneRow = await page.locator('.detail-actions .icon-button').evaluateAll(buttons => {
    const tops = buttons.map(button => button.getBoundingClientRect().top);
    return buttons.length >= 4 && Math.max(...tops) - Math.min(...tops) < 6;
  });
  expect(showActionsOneRow).toBe(true);

  for (const linkName of ['Favourites', 'Watch History'] as const) {
    await page.getByRole('button', { name: 'Open navigation' }).click();
    await page.getByRole('link', { name: linkName, exact: true }).click();
    await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText(linkName);
    const tabsHeight = await page.locator('.tabs-responsive').evaluate(el => el.getBoundingClientRect().height);
    expect(tabsHeight).toBeLessThanOrEqual(48);
  }

  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Downloads', exact: true }).click();
  await expect(page.locator('.sidebar-brand h1.mobile-page-title')).toHaveText('Downloads');
  const compactDownloads = await page.locator('.downloads-mobile-top').boundingBox();
  expect(compactDownloads).not.toBeNull();
  expect(compactDownloads!.height).toBeLessThan(120);
  await expect(page.locator('.downloads-page .heading')).toHaveCount(0);
  await expect(page.locator('.downloads-page .storage')).toHaveCount(0);
});

test('YouTube external browser handoff uses a new tab and persists watched', async ({ page, context }) => {
  let watched = false;
  const video = { id: 'abcdefghijk', title: 'Browser YouTube upload', channel: 'Channel', published: '2026-01-01' };
  await page.route('**/api/v1/youtube/**', async route => {
    const path = new URL(route.request().url()).pathname;
    let data: unknown = { items: [] };
    if (path.endsWith('/status')) data = { configured: true, connected: true, can_manage: true, pending: false };
    if (path.endsWith('/videos')) data = { items: [{ ...video, watched }] };
    if (path.endsWith('/watched')) { watched = true; data = { updated: true }; }
    await route.fulfill({ json: data });
  });
  await context.route('https://www.youtube.com/**', route => route.fulfill({ body: 'YouTube destination' }));
  await signIn(page);
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await expect(page.locator('.subscriptions')).toBeVisible();
  await expect(page.locator('.subscriptions input')).toHaveCount(0);
  await expect(page.locator('.subscriptions')).toHaveClass(/categories/);
  await page.getByRole('button', {name:'Search videos', exact:true}).click();
  await expect(page.getByRole('searchbox',{name:'Search videos',exact:true})).toBeVisible();
  for(const width of [390,900,1440]){
    await page.setViewportSize({width,height:900});
    await expect.poll(() => page.evaluate(() => innerWidth)).toBe(width);
    await expect.poll(()=>page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
  }
  const videoCard = page.getByText(video.title, { exact: true });
  await videoCard.click({ button: 'right' });
  const dialog = page.getByRole('dialog', { name: video.title });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Play on YouTube', exact: true })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Add to favourites', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  const [target, watchedUpdate] = await Promise.all([
    page.waitForEvent('popup'),
    page.waitForResponse(response =>
      response.request().method() === 'PUT' && new URL(response.url()).pathname === '/api/v1/youtube/watched'),
    videoCard.click(),
  ]);
  await expect(target).toHaveURL('https://www.youtube.com/watch?v=abcdefghijk');
  // Return to the IPTV tab before checking its refreshed UI in Firefox.
  await target.close();
  expect(watchedUpdate.ok()).toBe(true);
  await expect(page.locator('.home')).toBeVisible();
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await expect(page.locator('.youtube-feed .card-link').first().getByRole('img', { name: 'Watched' })).toBeVisible();
  await page.getByRole('button', { name: 'Unwatched only', exact: true }).click();
  await expect(page.getByText('No videos found')).toBeVisible();
  expect(watched).toBe(true);
});

test('Watch Next YouTube context menu fits desktop and narrow browser screens', async ({page}) => {
  const channel = 'UC1234567890123456789012';
  const video = {id:'abcdefghijk',title:'Browser YouTube upload',channel:'Channel',channel_id:channel,published:'2026-01-01',automatic_next:true};
  let tracked=false;
  await page.route('**/api/v1/youtube/**', async route=>{
    const path=new URL(route.request().url()).pathname;
    let data:unknown={items:[]};
    if(path.endsWith('/status')) data={configured:true,connected:true,can_manage:true,pending:false};
    if(path.endsWith('/queue')) data={items:tracked?[video]:[]};
    if(path.endsWith('/subscriptions')) data={items:[{id:channel,title:'Browser channel',watch_next_tracked:tracked}]};
    if(path.endsWith('/videos')) data={items:[video]};
    if(path.endsWith('/watch-next')) {
      const body = route.request().postDataJSON();
      expect(body).toEqual({id:channel,action:tracked?'hide':'add'});
      tracked = body.action === 'add';
      data={updated:true};
    }
    await route.fulfill({json:data});
  });
  await signIn(page);
  const card=page.getByRole('region',{name:'Watch Next'}).locator('.card-link', { hasText: 'Browser YouTube upload' });
  await expect(card).toHaveCount(0);
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  await page.getByRole('button',{name:'Browser channel',exact:true}).click();
  const channelActions = page.getByRole('group',{name:'Channel actions'});
  await channelActions.getByRole('button',{name:'Add to Watch Next'}).click();
  await expect(channelActions.getByRole('button',{name:'Remove from Watch Next'})).toHaveAttribute('aria-pressed','true');
  await page.getByRole('link',{name:'Home',exact:true}).click();
  await expect(card).toBeVisible();
  await card.click({button:'right'});
  const dialog=page.getByRole('dialog',{name:video.title});
  await expect(dialog).toBeVisible();
  for(const width of [1440,390]){
    await page.setViewportSize({width,height:800});
    const fits=await dialog.evaluate(element=>{
      const box=element.getBoundingClientRect();
      const buttons=Array.from(element.querySelectorAll('footer button'));
      const first=buttons[0].getBoundingClientRect();
      return buttons.length===3 && buttons.every((button,i)=>{
        const r=button.getBoundingClientRect();
        return r.left>=box.left && r.right<=box.right && button.scrollWidth<=button.clientWidth+1 &&
          Math.abs(r.left-first.left)<2 && Math.abs(r.width-first.width)<2 &&
          (i===0 || r.top>=buttons[i-1].getBoundingClientRect().bottom);
      });
    });
    expect(fits).toBe(true);
  }
  await dialog.getByRole('button', { name: 'Go to video', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'YouTube', exact: true })).toBeVisible();
  await expect(page.locator('.youtube-feed [data-focus-id="youtube:abcdefghijk"]')).toBeFocused();
  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await card.click({ button: 'right' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button',{name:'Remove from Watch Next'}).click();
  await expect(card).toHaveCount(0);
});

test('sets a password and restores password sign-in across browser sessions', async ({ browser, page, request }) => {
  test.setTimeout(45_000);
  const originalToken = 'b'.repeat(64);
  const password = 'browser-fixture-password';
  await signIn(page, originalToken);
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: /^(Set|Reset) password$/ }).click();
  const dialog = page.getByRole('dialog', { name: /^(Set|Reset) password$/ });
  await dialog.getByLabel('Client token', { exact: true }).fill(originalToken);
  await dialog.getByLabel('New password', { exact: true }).fill(password);
  await dialog.getByLabel('Confirm password', { exact: true }).fill(password);
  await dialog.getByRole('button', { name: 'Save password', exact: true }).click();
  await expect(page.getByText('Password saved. Existing password sessions have been signed out.')).toBeVisible();
  await page.locator('.profile-control > button').click();
  await page.getByRole('button', { name: 'Choose connection', exact: true }).click();
  await page.getByLabel('Use legacy client token').uncheck();
  await expect(page.getByLabel('Client ID', { exact: true })).toHaveCount(0);
  await page.getByLabel('Connection label').fill('Password grant');
  await page.getByLabel('Password', { exact: true }).fill('incorrect-password');
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByRole('alert')).toHaveText('Login failed. Check your password.');
  await page.getByLabel('Password', { exact: true }).fill(password);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByText('Server connected')).toBeVisible();
  const cookie = (await page.context().cookies()).find(cookie => cookie.name.startsWith('media_hub_session_'))!;
  const session = cookie.value;
  expect(cookie.httpOnly).toBe(true);
  expect(cookie.sameSite).toBe('Strict');
  expect(cookie.expires).toBeGreaterThan(Date.now() / 1000);
  expect(session).toMatch(/^[0-9a-f]{64}$/);
  expect(session).not.toBe(originalToken);
  expect(await page.evaluate(secrets => {
    const storage = JSON.stringify([sessionStorage, localStorage, document.cookie]);
    return secrets.some(secret => storage.includes(secret));
  }, [password, session])).toBe(false);
  await page.reload();
  await expect(page.getByText('Server connected')).toBeVisible();
  const reopened = await browser.newContext({ storageState: await page.context().storageState() });
  try {
    const restored = await reopened.newPage();
    await restored.goto(new URL('/', page.url()).href);
    await expect(restored.getByText('Server connected')).toBeVisible();
    await expect(restored.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  } finally {
    await reopened.close();
  }
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('button', { name: '+ Add Portal', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Reset password', exact: true })).toBeVisible();
  expect((await request.put('/api/v1/password', { headers: { Authorization: 'Bearer ' + session }, data: { password: 'unauthorized-reset', token: session } })).status()).toBe(403);
  expect((await request.post('/api/v1/portals', { headers: { Authorization: 'Bearer ' + session }, data: { label: 'Bad', url: 'https://bad.example', mac: '02:00:00:00:00:33' } })).status()).toBe(403);
  expect((await request.put('/api/v1/password', { headers: { Authorization: 'Bearer ' + session }, data: { password: 'replacement-fixture-password', token: originalToken } })).status()).toBe(200);
  await expect(page.locator('.connection-page').getByRole('alert')).toHaveText('Your saved connection was signed out. Sign in again.', { timeout: 15_000 });
  expect((await request.get('/api/v1/portals', { headers: { Authorization: 'Bearer ' + session } })).status()).toBe(401);
  expect((await request.get('/api/v1/portals', { headers: { Authorization: 'Bearer ' + originalToken } })).status()).toBe(200);
  await expect(page.getByLabel('Connection label')).toHaveValue('Password grant');
  await page.getByLabel('Connection label').fill('Replacement grant');
  await page.getByLabel('Password', { exact: true }).fill('replacement-fixture-password');
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.reload();
  await expect(page.getByText('Server connected')).toBeVisible();
  const replacement = (await page.context().cookies()).find(candidate => candidate.name.startsWith('media_hub_session_') && candidate.name !== cookie.name)!;
  await page.locator('.profile-control > button').click();
  await page.getByRole('button', { name: 'Choose connection', exact: true }).click();
  await page.getByRole('button', { name: 'Remove', exact: true }).last().click();
  await expect(page.getByRole('button', { name: /Replacement grant/ })).toHaveCount(0);
  expect((await page.context().cookies()).some(candidate => candidate.name === replacement.name)).toBe(false);
  expect((await request.get('/api/v1/portals', { headers: { Authorization: 'Bearer ' + replacement.value } })).status()).toBe(401);
});

test('adds, edits and deletes server-backed portals without exposing secrets to the browser', async ({ page }) => {
  await signIn(page, token);
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.locator('.portal-list .panel.portal')).toHaveCount(1);
  await page.getByRole('button', { name: '+ Add Portal', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Add portal', exact: true });
  await expect(dialog.getByRole('checkbox', { name: 'Allow multiple simultaneous streams' })).toBeChecked();
  await dialog.getByLabel('Name', { exact: true }).fill('Second portal');
  await dialog.getByLabel('Portal URL', { exact: true }).fill('https://second.example/stalker_portal');
  await dialog.getByLabel('MAC address', { exact: true }).fill('02:00:00:00:00:44');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const card = page.locator('.portal-list .panel.portal').filter({ hasText: 'Second portal' });
  await expect(card).toBeVisible();
  await card.getByRole('button', { name: 'Edit Second portal', exact: true }).click();
  const editDialog = page.getByRole('dialog', { name: 'Edit portal', exact: true });
  await editDialog.getByLabel('Name', { exact: true }).fill('Second portal edited');
  await editDialog.getByRole('checkbox', { name: 'Allow multiple simultaneous streams' }).uncheck();
  await editDialog.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editDialog).toHaveCount(0);
  await page.reload();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  const editedCard = page.locator('.portal-list .panel.portal').filter({ hasText: 'Second portal edited' });
  await expect(editedCard).toBeVisible();
  await editedCard.getByRole('button', { name: 'Edit Second portal edited', exact: true }).click();
  const settingsDialog = page.getByRole('dialog', { name: 'Edit portal', exact: true });
  await expect(settingsDialog.getByRole('checkbox', { name: 'Allow multiple simultaneous streams' })).not.toBeChecked();
  await settingsDialog.getByRole('button', { name: 'Delete portal', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Delete portal?', exact: true })).toBeVisible();
  const deletionResponse = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/portals\//.test(response.url()));
  await page.getByRole('dialog', { name: 'Delete portal?', exact: true }).getByRole('button', { name: 'Delete portal', exact: true }).click();
  await expect(deletionResponse).resolves.toBeTruthy();
  await expect(page.locator('.portal-list .panel.portal')).toHaveCount(1);
});


test('arrow browsing coalesces sidebar history and leaves explicit actions untouched', async ({ page }) => {
  await signIn(page);
  await expect(page.getByText('Server connected')).toBeVisible();
  const nav = page.getByRole('navigation', { name: 'Main navigation' });
  const home = nav.getByRole('link', { name: 'Home', exact: true });
  const live = nav.getByRole('link', { name: 'Live TV', exact: true });
  const catchup = nav.getByRole('link', { name: 'Catch-up', exact: true });
  const movies = nav.getByRole('link', { name: 'Movies', exact: true });
  const before = await page.evaluate(() => history.length);
  await home.focus();
  await page.keyboard.press('ArrowDown');
  await expect(live).toBeFocused();
  await expect(live).toHaveAttribute('aria-current', 'page');
  await expect(page.locator('video')).toHaveCount(0);
  await page.keyboard.press('ArrowDown');
  await expect(catchup).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(movies).toBeFocused();
  await expect(movies).toHaveAttribute('aria-current', 'page');
  expect(await page.evaluate(() => history.length)).toBe(before + 1);
  await page.goBack();
  await expect(home).toBeFocused();
  await expect(home).toHaveAttribute('aria-current', 'page');
  await page.goForward();
  await expect(movies).toHaveAttribute('aria-current', 'page');
  await expect(page.locator('video')).toHaveCount(0);
});

test('browser player arrows switch only live channels and Previous/Next buttons switch media', async ({ page }) => {
  await signIn(page, 'b'.repeat(64));
  await expect(page.getByText('Server connected')).toBeVisible();

  // Live TV: Up/Down switches channels even when the video surface has cleared button focus.
  await page.route('**/api/v1/catalog?*', async route => {
    const url = new URL(route.request().url());
    const response = await route.fetch();
    const data = await response.json();
    if (url.searchParams.get('kind') === 'live' && Array.isArray(data.items) && data.items.length === 1) {
      data.items.push({ ...data.items[0], id: '2', title: 'Sports', channel_number: 13 });
    }
    await route.fulfill({ response, json: data });
  });
  await page.route('**/api/v1/browser/playback', async route => {
    const body = route.request().postDataJSON();
    if (body?.id === '2' || body?.episode === '202') {
      await route.fulfill({ json: { id: 99, url: '/api/v1/browser/stream/reader/missing', resume: 0, lease_seconds: 120, hls: false } });
      return;
    }
    await route.continue();
  });

  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const channelRow = page.locator('.channel-list').getByRole('button', { name: 'News', exact: true });
  await channelRow.focus();
  await page.keyboard.press('Enter');
  const overlay = page.locator('.player-overlay');
  await expect(overlay.getByRole('heading')).toContainText('News');
  await expect(overlay.getByRole('button', { name: 'Back', exact: true })).toHaveAttribute('tabindex', '-1');
  await expect(overlay.getByRole('button', { name: 'Pause live TV' })).toBeFocused();

  await page.keyboard.press('ArrowDown');
  await expect(overlay.getByRole('heading')).toContainText('Sports');
  await overlay.locator('.video-surface').click({ force: true });
  await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(true);
  await page.keyboard.press('ArrowUp');
  await expect(overlay.getByRole('heading')).toContainText('News');
  await overlay.getByRole('button', { name: 'Next channel' }).click();
  await expect(overlay.getByRole('heading')).toContainText('Sports');
  await overlay.getByRole('button', { name: 'Previous channel' }).click();
  await expect(overlay.getByRole('heading')).toContainText('News');
  await page.keyboard.press('Escape');
  await expect(overlay).toHaveCount(0);
  await expect(channelRow).toBeFocused();

  // Movie: Up/Down moves between seek and controls, never focuses Back, and does not cycle.
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.getByRole('button', { name: 'Movie', exact: true }).click();
  await page.getByRole('button', { name: 'Play movie', exact: true }).click();
  await expect(page.locator('video')).toBeVisible();
  const seek = page.getByRole('slider', { name: 'Playback position' });
  await expect(seek).toBeEnabled();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await expect(page.getByRole('button', { name: 'Back', exact: true })).not.toBeFocused();
  await page.locator('.video-surface').click({ force: true });
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Movie', exact: true }).first()).toBeVisible();

  // TV Show: arrows navigate controls; explicit episode buttons switch episodes.
  await page.route('**/api/v1/series?*', async route => {
    if (new URL(route.request().url()).searchParams.get('browse') === 'true') {
      await route.continue();
      return;
    }
    const response = await route.fetch();
    const data = await response.json();
    if (Array.isArray(data.episodes) && data.episodes.length === 1) {
      data.episodes.push({ ...data.episodes[0], id: '202', watch_id: '202', title: 'Episode 8', episode_order: 1 });
    }
    await route.fulfill({ response, json: data });
  });
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Series', exact: true }).click();
  await page.getByRole('button', { name: /^Episode 7/ }).click();
  const heading = page.locator('.overlay-header h1');
  await expect(heading).toContainText('S1 E1 · Episode 7');
  await page.keyboard.press('ArrowDown');
  await expect(heading).toContainText('S1 E1 · Episode 7');
  await page.getByRole('button', { name: 'Next episode' }).click();
  await expect(heading).toContainText('S1 E2 · Episode 8');
  await page.locator('.video-surface').click({ force: true });
  await page.keyboard.press('ArrowUp');
  await expect(heading).toContainText('S1 E2 · Episode 8');
  await page.getByRole('button', { name: 'Previous episode' }).click();
  await expect(heading).toContainText('S1 E1 · Episode 7');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Series', exact: true }).first()).toBeVisible();
});

test('browser Live TV selection is immediate and category switching restores the last channel', async ({ page }) => {
  await signIn(page, 'b'.repeat(64));
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.route('**/api/v1/catalog?*', async route => {
    const response = await route.fetch();
    const data = await response.json();
    if (new URL(route.request().url()).searchParams.get('kind') === 'live' && data.items?.length === 1)
      data.items.push({ ...data.items[0], id: '2', title: 'Sports', channel_number: 13 });
    await route.fulfill({ response, json: data });
  });
  await page.route('**/api/v1/browser/playback', async route => {
    if (route.request().postDataJSON()?.id === '2') {
      await route.fulfill({ json: { id: 99, url: '/api/v1/browser/stream/reader/missing', resume: 0, lease_seconds: 120, hls: false } });
    } else await route.continue();
  });
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const channels = page.locator('.channel-list');
  const news = channels.getByRole('button', { name: 'News', exact: true });
  const sports = channels.getByRole('button', { name: 'Sports', exact: true });
  await expect(news).toHaveAttribute('aria-current', 'true');
  await news.focus();
  await page.keyboard.press('ArrowDown');
  await expect(sports).toBeFocused();
  await expect(sports).toHaveAttribute('aria-current', 'true');
  await expect(sports).toHaveCSS('outline-style', 'none');
  await expect(page.locator('.live-title h2')).toHaveText('Sports');
  const categories = page.locator('.categories');
  await categories.locator('button[data-focus-id^="category:"]').first().click();
  await expect(news).toHaveAttribute('aria-current', 'true');
  await categories.getByRole('button', { name: 'All Channels', exact: true }).click();
  await expect(sports).toHaveAttribute('aria-current', 'true');
  await expect(page.locator('.live-title h2')).toHaveText('Sports');
});

test('browser YouTube grid scrolls row by row while Down is held', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.route('**/api/v1/youtube/**', async route => {
    const path = new URL(route.request().url()).pathname;
    let data: unknown = { items: [] };
    if (path.endsWith('/status')) data = { configured: true, connected: true, can_manage: true, pending: false };
    if (path.endsWith('/videos')) data = { items: Array.from({ length: 48 }, (_, i) => ({
      id: 'video' + String(i).padStart(6, '0'), title: 'Video ' + i, channel: 'Channel', published: '2026-01-01'
    })) };
    await route.fulfill({ json: data });
  });
  await signIn(page);
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  const feed = page.locator('.youtube-feed');
  const cards = feed.locator('.card-link');
  await expect(cards).toHaveCount(48);
  await expect(feed).toHaveCSS('overflow-y', 'auto');
  await expect(page.locator('html')).toHaveClass(/\bbrowser-client\b/);
  await expect(page.locator('html')).not.toHaveClass(/\btv\b/);
  // Playwright's headless Firefox can force scrollbars hidden even when
  // the page requests auto. Compare with an independent native scrollport
  // so a browser-wide override does not masquerade as an application bug.
  const nativeWidth = await page.evaluate(() => {
    const probe = document.createElement('div');
    probe.style.cssText = 'position:fixed;left:-200px;top:0;width:100px;height:100px;overflow-y:scroll;scrollbar-width:auto;scrollbar-gutter:stable';
    const child = document.createElement('div');
    child.style.height = '300px';
    probe.append(child);
    document.body.append(probe);
    try { return getComputedStyle(probe).getPropertyValue('scrollbar-width'); }
    finally { probe.remove(); }
  });
  expect(['auto', 'none']).toContain(nativeWidth);
  await expect(feed).toHaveCSS('scrollbar-width', nativeWidth);
  // This app-specific gutter policy remains testable even when the engine
  // suppresses native scrollbar painting. TV uses the default auto gutter.
  await expect(feed).toHaveCSS('scrollbar-gutter', 'stable');
  await cards.first().focus();
  const position = () => feed.evaluate(el => document.activeElement!.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop);
  let previous = await position();
  try {
    for (let i = 0; i < 5; i++) {
      await page.keyboard.down('ArrowDown');
      const next = await position();
      expect(next).toBeGreaterThan(previous + 5);
      previous = next;
    }
  } finally { await page.keyboard.up('ArrowDown'); }
  await expect.poll(() => feed.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
});

test('series episode, season menu, show menu and Back navigate vertically', async ({ page }) => {
  await signIn(page, 'b'.repeat(64));
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Series', exact: true }).click();
  await expect(page.locator('[data-focus-id="detail-play"]')).toBeFocused();
  const episode = page.locator('.episode-list .episode > button:first-child').first();
  const seasonMenu = page.locator('.season-actions button:enabled');
  const showMenu = page.locator('.detail-hero .actions button:enabled');
  const back = page.locator('.heading.with-back .icon-button');
  await episode.focus();
  await page.keyboard.press('ArrowUp');
  await expect(seasonMenu.first()).toBeFocused();
  const count = await seasonMenu.count();
  for (let index = 1; index < count; index++) {
    await page.keyboard.press('ArrowRight');
    await expect(seasonMenu.nth(index)).toBeFocused();
  }
  await expect(seasonMenu.last()).toHaveText('Oldest first');
  await page.keyboard.press('ArrowUp');
  const moreInfo = page.locator('.detail-hero .synopsis-toggle');
  if (await moreInfo.count()) {
    await expect(moreInfo).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(moreInfo).toHaveText('Show less');
    await page.keyboard.press('ArrowUp');
  }
  await expect(showMenu.first()).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(showMenu.first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  if (await moreInfo.count()) {
    await expect(moreInfo).toBeFocused();
    await page.keyboard.press('ArrowDown');
  }
  await expect(seasonMenu.last()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(episode).toBeFocused();
});

test('held vertical keys stop at series episode boundaries in the browser', async ({ page }) => {
  await signIn(page, 'b'.repeat(64));
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Series', exact: true }).click();
  const first = page.locator('.episode-list .episode > button:first-child').first();
  await first.focus();
  try {
    for (let i = 0; i < 8; i++) await page.keyboard.down('ArrowUp');
    await expect(first).toBeFocused();
  } finally { await page.keyboard.up('ArrowUp'); }
  await expect(first).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.locator('.season-actions button:enabled').first()).toBeFocused();
});

test('catalog header returns to the content that opened it', async ({ page }) => {
  await signIn(page, 'b'.repeat(64));
  for (const name of ['Movies', 'TV Shows', 'Live TV']) {
    await page.getByRole('link', { name, exact: true }).click();
    const content = page.locator(name === 'Live TV' ? '.channel-list .channel-row > button:first-child' : '.poster-grid .card-link').first();
    await content.focus();
    await page.keyboard.press('ArrowUp');
    await expect(page.locator('.heading [data-browse-toolbar] :focus')).toHaveCount(1);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowDown');
    await expect(content).toBeFocused();
  }
});

test('browser category editor shows an inset row focus ring', async ({ page }) => {
  await signIn(page, 'b'.repeat(64));
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.getByRole('button', { name: 'Edit categories', exact: true }).click();
  const checkbox = page.getByRole('dialog', { name: 'Edit categories' }).getByRole('checkbox').first();
  await page.keyboard.press('Tab');
  await checkbox.focus();
  await expect.poll(() => checkbox.evaluate(async (element: Element) => {
    const row = element.closest('label')!;
    const list = row.closest('.checkbox-list')!;
    const style = getComputedStyle(row);
    const rect = row.getBoundingClientRect(), bounds = list.getBoundingClientRect();
    return element.matches(':focus-visible') && style.outlineStyle === 'solid' &&
      parseFloat(style.outlineOffset) <= -parseFloat(style.outlineWidth) &&
      getComputedStyle(element).outlineStyle === 'none' &&
      rect.left >= bounds.left && rect.right <= bounds.right;
  })).toBe(true);
});

if (process.env.MEDIA_HUB_BROWSER_TEST_FORMAT !== 'webm') {
  test('live HLS retries incompatible codecs once in a local worker on the same lease', async ({page}) => {
    const starts: string[] = [];
    const downloads: string[] = [];
    page.on('request', r => {
      if (r.url().endsWith('/api/v1/browser/playback')) starts.push(r.url());
      if (r.url().endsWith('.wasm')) downloads.push(r.url());
    });
    await page.route('**/api/v1/browser/stream/**', async route => {
      if (route.request().url().includes('?part=')) return route.continue();
      const response = await route.fetch();
      const body = (await response.text()).replace('BANDWIDTH=800000', 'BANDWIDTH=800000,CODECS="avc1.64001e,unknown"');
      await route.fulfill({ response, body });
    });
    await signIn(page, 'b'.repeat(64));
    await expect(page.getByText('Server connected')).toBeVisible();
    expect(downloads).toHaveLength(0);
    await page.getByRole('link', { name: 'Live TV' }).click();
    await expect.poll(() => page.locator('video').evaluate(v => v.currentTime), { timeout: 20000 }).toBeGreaterThan(1);
    expect(downloads).toHaveLength(1);
    expect(starts).toHaveLength(1);
    const released = page.waitForResponse(r => r.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(r.url()));
    await page.getByRole('link', { name: 'Home', exact: true }).click();
    expect((await released).ok()).toBe(true);
    await expect.poll(() => page.workers().length).toBe(0);
  });

  test('live HLS stops after one failed local decode retry', async ({page}) => {
    let workers = 0;
    await page.route('**/live-compat.worker-*.js', route => { workers++; return route.abort(); });
    await signIn(page, 'b'.repeat(64));
    await expect(page.getByText('Server connected')).toBeVisible();
    await page.getByRole('link', { name: 'Live TV' }).click();
    const video = page.locator('video');
    await expect.poll(() => video.evaluate(v => v.currentTime)).toBeGreaterThan(0);
    expect(workers).toBe(0);
    const released = page.waitForResponse(r => r.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(r.url()));
    await video.evaluate(v => {
      Object.defineProperty(v, 'error', { configurable: true, value: { code: MediaError.MEDIA_ERR_DECODE } });
      v.dispatchEvent(new Event('error'));
      delete (v as { error?: unknown }).error;
    });
    await expect(page.getByRole('alert')).toContainText('Local playback conversion failed');
    expect((await released).ok()).toBe(true);
    expect(workers).toBe(1);
  });
}

test('a natural movie end closes the browser lease and returns Home', async ({ page }) => {
  await signIn(page);
  await page.getByRole('link', {name:'Movies', exact:true}).click();
  await page.getByRole('button', {name:'Movie', exact:true}).click();
  await page.getByRole('button', {name:'Play movie', exact:true}).click();
  const video = page.locator('video');
  await expect.poll(() => video.evaluate(v => v.currentTime)).toBeGreaterThan(0);
  const released = page.waitForResponse(response => response.request().method() === 'DELETE' && /\/api\/v1\/playback\/\d+$/.test(response.url()));
  await video.evaluate(v => { v.currentTime = v.duration - 0.3; });
  await expect(page.locator('.home')).toBeVisible();
  await expect(video).toHaveCount(0);
  expect((await released).ok()).toBe(true);
  await expect(page.getByRole('region', {name:'Continue Watching'}).getByRole('button', {name:'Movie'})).toHaveCount(0);
});

test('Local Library scans folders and plays movies and grouped episodes',async({page,request})=>{
  await signIn(page,'c'.repeat(64));
  await page.getByRole('link',{name:'Settings',exact:true}).click();
  const click=(name:string)=>page.getByRole('button',{name,exact:true}).click({timeout:7000});
  await click('Local Library');
  await expect(page.getByText(/Available · 1 items/)).toHaveCount(2);
  await click('Open in Movies');
  await page.getByText('North Pier',{exact:true}).first().click({timeout:7000});
  await expect(page.getByText('Harbor story.')).toBeVisible();
  await click('Play');
  const video=page.locator('video');
  await expect.poll(()=>video.evaluate(v=>v.currentTime)).toBeGreaterThan(0);
  const stream=new URL(await video.evaluate(v=>v.currentSrc));
  expect(stream.pathname).toMatch(/^\/api\/v1\/saved\/stream\/library\//);
  expect((await request.get(stream.pathname,{headers:{Range:'bytes=10-19'}})).status()).toBe(206);
  await click('Forward 10 seconds');
  await expect.poll(()=>video.evaluate(v=>v.currentTime)).toBeGreaterThan(10);
  const closed=page.waitForResponse(r=>r.request().method()==='DELETE'&&r.url().includes('/playback/'));
  await page.goBack();
  expect((await closed).ok()).toBe(true);
  await page.getByRole('link',{name:'TV Shows',exact:true}).click();
  await page.getByRole('button',{name:/Favourite Hindi/}).click();
  await page.getByText('Signal House',{exact:true}).first().click({timeout:7000});
  await page.getByRole('button',{name:'Play Arrival',exact:true}).click({timeout:7000});
  await expect.poll(()=>video.evaluate(v=>v.currentTime)).toBeGreaterThan(0);
});
