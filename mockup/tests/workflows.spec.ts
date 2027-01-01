import { expect, test } from '@playwright/test';

test('Home fits three independent shelves at reference size', async ({ page }) => {
  await page.goto('/');
  for (const label of ['Recently Opened Channels', 'Continue Watching', 'Watch Next']) {
    const shelf = page.getByRole('region', { name: label });
    await expect(shelf).toBeInViewport({ ratio: .99 });
    const rail = shelf.locator('.rail');
    expect(await rail.evaluate(element => element.scrollWidth > element.clientWidth)).toBe(true);
    const others = page.locator('.rail');
    const before = await others.evaluateAll(rails => rails.map(element => element.scrollLeft));
    await shelf.getByRole('button', { name: 'More ' + label }).click();
    await expect.poll(() => rail.evaluate(element => element.scrollLeft)).toBeGreaterThan(0);
    const after = await others.evaluateAll(rails => rails.map(element => element.scrollLeft));
    expect(after.filter((value, index) => before[index] === 0 && value > 0)).toHaveLength(1);
    await expect(shelf.getByRole('button', { name: 'Previous ' + label })).toHaveAttribute('tabindex', '-1');
    await expect(shelf.getByRole('button', { name: 'More ' + label })).toHaveAttribute('tabindex', '-1');
  }
  const homeLink = page.getByRole('link', { name: 'Home' });
  await homeLink.focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'BBC One HD' })).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(homeLink).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Sky Sports Main Event HD' })).toBeFocused();
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press('ArrowRight');
    const fits = await page.evaluate(() => {
      const card = document.activeElement?.getBoundingClientRect();
      const rail = document.activeElement?.closest('.rail')?.getBoundingClientRect();
      return !!card && !!rail && card.left >= rail.left && card.right <= rail.right;
    });
    expect(fits).toBe(true);
  }
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('region', { name: 'Continue Watching' }).locator('.card-link:focus')).toHaveCount(1);
  expect(await page.evaluate(() => {
    const card = document.activeElement?.getBoundingClientRect();
    const rail = document.activeElement?.closest('.rail')?.getBoundingClientRect();
    return !!card && !!rail && card.left >= rail.left && card.right <= rail.right;
  })).toBe(true);
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('region', { name: 'Watch Next' }).locator('.card-link:focus')).toHaveCount(1);
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('region', { name: 'Watch Next' }).locator('.card-link:focus')).toHaveCount(1);
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('region', { name: 'Continue Watching' }).locator('.card-link:focus')).toHaveCount(1);
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('region', { name: 'Recently Opened Channels' }).locator('.card-link:focus')).toHaveCount(1);
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('region', { name: 'Recently Opened Channels' }).locator('.card-link:focus')).toHaveCount(1);
  for (let i = 0; i < 12; i++) await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('region', { name: 'Recently Opened Channels' }).locator('.card-link').last()).toBeFocused();
});

test('browse, hide categories, search, favourite and switch profile', async ({ page }) => {
  await page.goto('/#movies');
  await page.getByRole('button', { name: 'Filter movies', exact: true }).click();
  await page.getByRole('searchbox', { name: 'Filter movies' }).fill('dune');
  await expect(page.getByRole('button', { name: 'Dune: Part Two', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Edit categories' }).click();
  await page.getByRole('checkbox', { name: /Sci-Fi/ }).uncheck();
  await page.getByRole('button', { name: 'Done', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Dune: Part Two', exact: true })).toHaveCount(0);
  await page.getByRole('link', { name: 'Search' }).click();
  await page.getByRole('searchbox').fill('inception');
  await page.getByRole('button', { name: 'Remove Inception from favourites' }).click();
  await page.getByRole('link', { name: 'Favourites' }).click();
  await expect(page.getByRole('button', { name: /Inception/ })).toHaveCount(0);
  await page.getByRole('button', { name: /Personal/ }).click();
  await page.getByRole('button', { name: 'Family', exact: true }).click();
  await expect(page.getByText('No matches found')).toBeVisible();
  await page.getByRole('link', { name: 'Movies' }).click();
  await expect(page.getByRole('button', { name: 'Sci-Fi 642', exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('button', { name: /Family/ })).toBeVisible();
  await page.getByRole('button', { name: /Family/ }).click();
  await page.getByRole('button', { name: 'Manage profiles' }).click();
  await page.getByRole('button', { name: 'Add Profile' }).click();
  await page.getByRole('textbox', { name: 'Name' }).fill('Cinema');
  await page.getByRole('button', { name: 'Save' }).click();
  await page.getByRole('button', { name: /^Cinema/ }).click();
  await expect(page.getByRole('button', { name: /Cinema Active/ })).toBeVisible();
});

test('live guide, replay and media watch progress survive reload', async ({ page }) => {
  const slider = page.getByRole('slider');
  async function seekAndWaitForCheckpoint(key: string, position: number) {
    const duration = Number(await slider.getAttribute('max'));
    await slider.fill(String(position));
    await expect.poll(() => page.evaluate(({ key, duration }) => {
      const state = JSON.parse(localStorage.getItem('media-hub-mockup-v1')!);
      return Math.round(state.profiles[state.active].progress[key] * duration);
    }, { key, duration })).toBe(position);
  }

  await page.goto('/#live/sky');
  const playChannel = page.getByRole('button', { name: 'Play channel', exact: true });
  await playChannel.click();
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toBeFocused();
  await expect(page.locator('.overlay-header .live-badge')).toHaveText('LIVE');
  await expect(page.locator('.playback-controls')).not.toContainText('Live');
  await expect(page.getByRole('button', { name: 'Fullscreen', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(playChannel).toBeFocused();
  await page.getByRole('button', { name: 'Open catch-up', exact: true }).click();
  await expect(page.getByRole('button', { name: /^Sky Sports Main Event HD/ })).toBeFocused();
  await expect(page.getByRole('button', { name: 'Go to live TV' })).toHaveCount(0);
  await expect(page.getByRole('searchbox')).toHaveCount(0);
  await page.getByRole('button', { name: 'Sun 6' }).click();
  await page.getByRole('button', { name: 'Watch Premier League: Classic Match', exact: true }).click();
  await expect(page.getByText(/CATCH-UP.*Sun 6/)).toBeVisible();
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await seekAndWaitForCheckpoint('catch-sky-3-4', 1234);
  await page.reload();
  await expect(slider).toHaveValue('1234');
  await page.getByRole('button', { name: 'Go live', exact: true }).click();
  const live = page.locator('.fixture-fullscreen');
  await expect(live.getByRole('heading')).toHaveText('Sky Sports Main Event HD');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Go live', exact: true })).toBeVisible();
  await page.goto('/#series/stranger');
  await page.getByRole('button', { name: 'Resume S3 E2' }).click();
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await seekAndWaitForCheckpoint('stranger', 2100);
  await page.keyboard.press('Escape');
  await page.getByRole('link', { name: 'Watch History' }).click();
  await expect(page.getByText(/S3 E2 · 70%/)).toBeVisible();
});

test('browse toolbar sorts both favourite groups and restores focus when closed', async ({ page }) => {
  await page.goto('/#live/sky');
  const toolbar = page.getByRole('group', { name: 'Browse actions' });
  const sort = toolbar.getByRole('button', { name: /^Sort:/ });
  const pin = toolbar.getByRole('button', { name: 'Pin favourites', exact: true });
  const dialog = page.getByRole('dialog', { name: 'Sort titles' });
  const channelRows = page.locator('.channel-list .channel-row > button:not(.favorite)');
  await sort.focus();
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('button', { name: /Last update/ })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(sort).toBeFocused();

  await sort.click();
  await dialog.getByRole('button', { name: 'Channel number (descending)' }).click();
  await expect(channelRows.nth(0)).toContainText('Sky Sports Main Event HD');
  await expect(channelRows.nth(1)).toContainText('BBC One HD');
  await expect(channelRows.nth(2)).toContainText('Dune Extra');
  await pin.click();
  await expect(pin).toHaveAttribute('aria-pressed', 'false');
  await expect(channelRows.nth(0)).toContainText('Dune Extra');
  await expect(channelRows).toHaveCount(15);
  await channelRows.last().scrollIntoViewIfNeeded();
  await expect(page.getByRole('button', { name: 'Remove BBC One HD from favourites' })).toBeVisible();

  await page.goto('/#movies');
  await sort.click();
  await expect(dialog.getByRole('button', { name: /Channel number/ })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Last update (newest first)' }).click();
  const titles = page.locator('.poster-grid .card-link strong');
  await expect(titles.nth(0)).toHaveText('Dune: Part Two');
  await expect(titles.nth(2)).toHaveText('All Pass');
  await pin.click();
  await expect(titles.nth(0)).toHaveText('All Pass');
});

test('Catch-up icon actions allow queuing a programme with the remote', async ({ page }) => {
  await page.goto('/?layout=tv#catchup/sky');
  const sort = page.getByRole('button', { name: /^Sort:/ });
  await expect(sort).toHaveAccessibleName('Sort: Channel number (ascending)');
  await sort.click();
  await page.keyboard.press('Escape');
  await expect(sort).toBeFocused();
  const filter = page.getByRole('button', { name: 'Filter channels', exact: true });
  await filter.click();
  await page.getByRole('searchbox').fill('sky sports');
  await expect(page.locator('.catch-channels .row-main')).toHaveCount(1);
  await page.getByRole('button', { name:'Watch Premier League: Classic Match', exact:true }).click();
  await expect(page.getByRole('button', { name:'Go live', exact:true })).toBeVisible();
  await page.getByRole('button', { name:'Back', exact:true }).click();
  await expect(page.getByRole('searchbox')).toHaveValue('sky sports');
  await page.getByRole('button', { name:'Back', exact:true }).click();
  await expect(filter).toBeFocused();
  const watch = page.getByRole('button', { name: 'Watch Premier League: Classic Match', exact: true });
  const download = page.getByRole('button', { name: 'Download Premier League: Classic Match', exact: true });
  await expect(watch).toHaveText(/Classic Match$/);
  await expect(download).toBeEmpty();
  await watch.focus();
  await page.keyboard.press('ArrowRight');
  await expect(download).toBeFocused();
  await page.keyboard.press('Enter');
  await page.getByRole('link', { name: 'Downloads' }).click();
  await expect(page.locator('.download-row').filter({ hasText: 'Premier League: Classic Match' })).toContainText('Sky Sports Main Event HD');
});

test('download confirmation, queue changes and persistence', async ({ page }) => {
  await page.clock.install();
  await page.goto('/#series/stranger');
  await page.getByRole('button', { name: /Season 2.*9 Episodes/ }).click();
  await page.getByRole('button', { name: 'Download season' }).click();
  await expect(page.getByRole('dialog').getByText('Stranger Things · Season 2')).toBeVisible();
  await page.getByRole('button', { name: 'Start download' }).click();
  await page.getByRole('link', { name: 'Downloads' }).click();
  const row = page.locator('.download-row').filter({ hasText: 'Season 2 · 9 episodes' });
  await expect(row.getByText('Queued')).toBeVisible();
  const movie = page.locator('.download-row').filter({ hasText: 'Dune: Part Two' });
  await movie.getByRole('button', { name: /Pause/ }).click();
  await page.reload();
  await expect(movie.getByText('Paused', { exact: true })).toBeVisible();
  await movie.getByRole('button', { name: /Resume/ }).click();
  await expect(movie.getByText('Downloading')).toBeVisible();
  await page.clock.fastForward(8000);
  await expect(movie.getByText('57% transferred')).toBeVisible();
  await row.getByRole('button', { name: /Cancel/ }).click();
  await expect(row).toHaveCount(0);
});

test('YouTube connection, subscriptions and simulated phone queue', async ({ page }) => {
  await page.goto('/#settings/YouTube');
  await page.getByRole('button', { name: 'Disconnect', exact: true }).click();
  await page.getByRole('button', { name: 'Connect Google', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Connect Google' }).click();
  await expect(page.getByText('viewer@example.com')).toBeVisible();
  await page.getByRole('link', { name: 'YouTube' }).click();
  await page.getByRole('button', { name: /Veritasium 3/ }).click();
  await page.getByRole('button', { name: 'Search videos' }).click();
  await page.getByRole('searchbox', { name: 'Search videos' }).fill('infinity');
  await expect(page.getByRole('button', { name: /Understanding infinity Veritasium/ })).toBeVisible();
  await page.goto('/#settings/YouTube');
  await page.getByRole('button', { name: 'Link with TV code' }).click();
  await page.getByRole('button', { name: 'Regenerate code' }).click();
  await expect(page.getByText('123 456 789 012')).toHaveCount(0);
  await page.getByRole('button', { name: 'Simulate phone pairing' }).click();
  await page.getByRole('button', { name: 'Play phone queue' }).click();
  await expect(page.getByRole('heading', { name: 'Up next' })).toBeVisible();
  await page.getByRole('button', { name: /An unexpected discovery Veritasium/ }).click();
  await expect(page.getByRole('heading', { name: 'An unexpected discovery' })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Up next' })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.getByRole('button', { name: 'Disconnect phone' }).click();
  await expect(page.getByRole('heading', { name: 'Up next' })).toHaveCount(0);
});

test('mobile header titles, menu order, single-row toolbars, Catch-up dates and compact tabs', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });

  await page.goto('/#home');
  const titlePositions = await page.evaluate(() => {
    const brand = document.querySelector('.sidebar-brand > strong')!.getBoundingClientRect();
    const title = document.querySelector('.sidebar-brand .mobile-page-title')!.getBoundingClientRect();
    const menu = document.querySelector('.sidebar-brand .mobile-menu')!.getBoundingClientRect();
    return { brandRight: brand.right, titleLeft: title.left, titleRight: title.right, menuLeft: menu.left };
  });
  expect(titlePositions.brandRight).toBeLessThanOrEqual(titlePositions.titleLeft + 1);
  expect(titlePositions.titleRight).toBeLessThanOrEqual(titlePositions.menuLeft + 1);
  await expect(page.locator('h1')).toHaveText('Home');

  await page.getByRole('button', { name: 'Open navigation' }).click();
  const navCoords = await page.evaluate(() => {
    const links = Array.from(document.querySelectorAll('.sidebar nav a'));
    const byText = (name: string) => links.find(el => el.textContent?.includes(name))!.getBoundingClientRect();
    return { live: byText('Live TV'), catchup: byText('Catch-up'), movies: byText('Movies'), search: byText('Search') };
  });
  expect(Math.abs(navCoords.catchup.left - navCoords.live.left)).toBeLessThanOrEqual(4);
  expect(navCoords.catchup.top).toBeGreaterThan(navCoords.live.top);
  expect(navCoords.catchup.top).toBeLessThan(navCoords.movies.top);
  expect(navCoords.search.left).toBeGreaterThan(navCoords.live.right);
  await page.getByRole('button', { name: 'Close navigation' }).click();

  for (const [route, filterName] of [['live', 'Filter channels'], ['movies', 'Filter movies'], ['series', 'Filter TV shows']] as const) {
    await page.goto('/#' + route);
    const singleRow = await page.locator('.browse-actions > button').evaluateAll(buttons => {
      const tops = buttons.map(button => button.getBoundingClientRect().top);
      return Math.max(...tops) - Math.min(...tops) < 6;
    });
    expect(singleRow, route).toBe(true);
    await expect(page.getByRole('searchbox', { name: filterName })).toHaveCount(0);
    await page.getByRole('button', { name: filterName, exact: true }).click();
    const box = page.getByRole('searchbox', { name: filterName });
    await expect(box).toBeFocused();
    await page.getByRole('button', { name: 'Close search', exact: true }).click();
    await expect(box).toHaveCount(0);
  }

  await page.setViewportSize({ width: 360, height: 844 });
  await page.goto('/#catchup/sky');
  await expect(page.locator('.mobile-page-title')).toHaveText('Catch-up');
  await page.setViewportSize({ width: 320, height: 844 });
  await page.getByRole('button', { name: 'Filter channels', exact: true }).click();
  await expect(page.getByRole('searchbox')).toBeFocused();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  const datesSingleRow = await page.locator('.dates').evaluate(container => {
    const items = Array.from(container.querySelectorAll('button')).map(el => el.getBoundingClientRect());
    const tops = items.map(rect => rect.top);
    return container.scrollWidth <= container.clientWidth + 1 && Math.max(...tops) - Math.min(...tops) < 6 && items.length < 9;
  });
  expect(datesSingleRow).toBe(true);
  await page.getByRole('button', { name: 'Previous day' }).click();
  await expect(page.locator('.dates [aria-pressed="true"]')).toBeVisible();

  await page.setViewportSize({ width: 490, height: 895 });
  await expect(page.locator('.mobile-page-title')).toHaveText('Live TV / Catch-up');

  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/#movies/oppenheimer');
  await expect(page.locator('h1')).toHaveText('Movies');
  await expect(page.getByRole('heading', { name: 'Oppenheimer', exact: true })).toHaveCount(1);

  await page.goto('/#series/stranger');
  await expect(page.locator('h1')).toHaveText('TV Shows');
  await expect(page.getByRole('heading', { name: 'Stranger Things', exact: true })).toHaveCount(1);
  const actionsOneRow = await page.locator('.detail-actions .icon-button').evaluateAll(buttons => {
    const tops = buttons.map(button => button.getBoundingClientRect().top);
    return buttons.length === 5 && Math.max(...tops) - Math.min(...tops) < 6;
  });
  expect(actionsOneRow).toBe(true);
  const seasonActionsOneRow = await page.locator('.season-actions > button').evaluateAll(buttons => {
    const tops = buttons.map(button => button.getBoundingClientRect().top);
    return Math.max(...tops) - Math.min(...tops) < 6;
  });
  expect(seasonActionsOneRow).toBe(true);

  for (const listRoute of ['favorites', 'history']) {
    await page.goto('/#' + listRoute);
    const tabsHeight = await page.locator('.tabs-responsive').evaluate(el => el.getBoundingClientRect().height);
    expect(tabsHeight).toBeLessThanOrEqual(48);
  }

  await page.goto('/#downloads');
  const compactTop = await page.locator('.downloads-mobile-top').boundingBox();
  expect(compactTop).not.toBeNull();
  expect(compactTop!.height).toBeLessThan(120);
  await expect(page.locator('.downloads-page p.muted')).toHaveCount(0);
});

test('mobile layouts and TV directional focus including Catch-up', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  for (const route of ['home', 'live', 'movies', 'movies/oppenheimer', 'series', 'series/stranger', 'search/dune', 'favorites', 'history', 'categories', 'profiles', 'settings', 'settings/Portal%20Management', 'settings/Profile%20Management', 'settings/Local%20Library', 'settings/YouTube', 'portals', 'catchup/sky', 'downloads', 'youtube', 'youtube/Veritasium', 'pair', 'video/stranger', 'catch-player/sky/3/5', 'youtube-player/light']) {
    await page.goto('/?mobile=' + encodeURIComponent(route) + '#' + route);
    await expect(page.locator('h1')).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth), route).toBeLessThanOrEqual(390);
  }
  await page.goto('/#home');
  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Movies' }).click();
  await expect(page.getByRole('heading', { name: 'Movies' })).toBeVisible();
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.goto('/?layout=tv#home');
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: /Personal/ })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('link', { name: 'Home' })).toBeFocused();
  for (const name of ['Home', 'Settings']) {
    const link = page.getByRole('link', { name });
    await link.focus();
    const clearance = await page.evaluate(() => {
      const a = document.activeElement?.getBoundingClientRect();
      const nav = document.querySelector('.sidebar nav')?.getBoundingClientRect();
      return !!a && !!nav && a.top - nav.top >= 5 && nav.bottom - a.bottom >= 5 && a.left - nav.left >= 5 && nav.right - a.right >= 5;
    });
    expect(clearance, name).toBe(true);
  }
  await page.getByRole('link', { name: 'Home' }).focus();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('button', { name: /Personal/ })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('button', { name: /Personal/ })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('link', { name: 'Home' })).toBeFocused();
  await page.getByRole('link', { name: 'Settings' }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('link', { name: 'Settings' })).toBeFocused();
  await page.getByRole('link', { name: 'Home' }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('link', { name: 'Live TV' })).toBeFocused();
  expect(await page.locator(':focus-visible').count()).toBe(1);
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Live TV', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Edit categories' }).click();
  await page.keyboard.press('ArrowDown');
  expect(await page.getByRole('dialog').locator(':focus').count()).toBe(1);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);

  await page.goto('/?layout=tv#catchup/sky');
  const catchupLink = page.getByRole('link', { name: 'Catch-up', exact: true });
  const sky = page.getByRole('button', { name: /^Sky Sports Main Event HD/ });
  const firstRecording = page.getByRole('button', { name: 'Watch Sports News', exact: true });
  const download = page.getByRole('button', { name: 'Download Sports News', exact: true });
  const back = page.getByRole('button', { name: 'Back', exact: true });
  const dateStrip = page.locator('.dates');
  const today = dateStrip.getByRole('button', { name: 'Today', exact: true });
  await expect(sky).toBeFocused();
  await expect(today).toHaveAttribute('aria-pressed','true');
  await page.keyboard.press('ArrowLeft');
  await expect(catchupLink).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(sky).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(firstRecording).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(download).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(today).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(today).toBeFocused();
  for(let i=0;i<9;i++) await page.keyboard.press('ArrowLeft');
  await expect(dateStrip.locator('button:focus')).toHaveCount(1);
  for(let i=0;i<9;i++) await page.keyboard.press('ArrowRight');
  await expect(today).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  for (const direction of ['Left','Up']) {
    await page.keyboard.press(`Arrow${direction}`);
    await expect(back).toBeFocused();
  }
  await page.keyboard.press('ArrowDown');
  await expect(today).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(download).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(sky).toBeFocused();
  await page.keyboard.down('ArrowUp');
  for(let i=0;i<12;i++) await page.keyboard.down('ArrowUp');
  await page.keyboard.up('ArrowUp');
  const firstChannel = page.locator('.catchup-channel-rows .row-main').first();
  await expect(firstChannel).toBeFocused();
  const refresh = page.getByRole('button',{name:'Refresh selected catch-up guide',exact:true});
  await page.keyboard.press('ArrowUp');
  await expect(refresh).toBeFocused();
  await page.keyboard.down('ArrowUp');
  for(let i=0;i<8;i++) await page.keyboard.down('ArrowUp');
  await page.keyboard.up('ArrowUp');
  await expect(refresh).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(refresh).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(firstChannel).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(firstRecording).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(today).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(dateStrip.getByRole('button',{pressed:true})).not.toHaveText('Today');
  await sky.click();
  await expect(today).toHaveAttribute('aria-pressed','true');
  await sky.click();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Live TV', exact: true })).toBeVisible();
  await expect(page.locator('.channel-list .channel-row > button:not(.favorite)').filter({ hasText: 'Sky Sports Main Event HD' })).toBeFocused();
  await page.getByRole('button', { name: 'Open catch-up', exact: true }).click();
  await expect(page.getByRole('button', { name: /^Sky Sports Main Event HD/ })).toBeFocused();
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Live TV', exact: true })).toBeVisible();
  await expect(page.locator('.channel-list .channel-row > button:not(.favorite)').filter({ hasText: 'Sky Sports Main Event HD' })).toBeFocused();

  await page.goto('/?layout=tv#video/stranger/S3%20E2%20%C2%B7%20The%20Mall%20Rats');
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeFocused();
  await expect(page.getByRole('button', { name: 'Fullscreen', exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Playback settings' }).click();
  await expect(page.getByRole('combobox', { name: 'Audio track' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Playback settings' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Stranger Things', exact: true })).toBeVisible();
});

test('settings consolidate management and show synthetic Local Library grants', async ({ page }) => {
  await page.goto('/#settings');
  await page.getByRole('link', { name: 'Settings' }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('link', { name: 'Settings' })).toBeFocused();
  await page.getByRole('link', { name: 'Home' }).focus();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('button', { name: /Personal/ })).toBeFocused();
  await expect(page.getByRole('navigation', { name: 'Main navigation' }).getByRole('link', { name: 'Portals', exact: true })).toHaveCount(0);
  const settings = page.locator('.settings-nav');
  await expect(settings.getByRole('button')).toHaveText(['Portal Management', 'Profile Management', 'Local Library', 'YouTube', 'Appearance', 'Remote control']);
  await expect(page.getByRole('heading', { name: 'Portal Management' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add Portal' })).toBeVisible();
  await settings.getByRole('button', { name: 'Profile Management' }).click();
  await expect(page.getByRole('button', { name: 'Add Profile' })).toBeVisible();
  await expect(settings.getByRole('button', { name: 'Local Library' })).toBeEnabled();
  await page.goto('/#settings/Local%20Library');
  await expect(page.getByRole('heading', { name: 'Local Library' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Personal Tamil' })).toBeVisible();
  await page.getByRole('button', { name: 'Add category', exact: true }).click();
  await page.getByRole('button', { name: 'Browse folders', exact: true }).click();
  await expect(page.getByRole('heading', { name: '/cinema' })).toBeVisible();
  await page.getByRole('button', { name: 'Use this folder', exact: true }).click();
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('button', { name: 'Scan', exact: true }).first().click();
  await expect(page.getByText('Movies · Available · 1 item')).toBeVisible();
  await settings.getByRole('button', { name: 'YouTube' }).click();
  await expect(page.getByText('Google account', { exact: true })).toBeVisible();
  await settings.getByRole('button', { name: 'Appearance' }).click();
  await page.getByRole('button', { name: /Vibrant Purple/ }).click();
  await page.reload();
  await expect(page.getByRole('button', { name: /Vibrant Purple/ })).toHaveAttribute('aria-pressed', 'true');
  await page.goto('/#portals');
  await expect(page.getByRole('heading', { name: 'Portal Management' })).toBeVisible();
});


test('automatic navigation uses selected fill rather than a focus box', async ({ page }) => {
  await page.goto('/#home');
  const nav = page.getByRole('navigation', { name: 'Main navigation' });
  await nav.getByRole('link', { name: 'Home', exact: true }).focus();
  await page.keyboard.press('ArrowDown');
  const live = nav.getByRole('link', { name: 'Live TV', exact: true });
  await expect(live).toBeFocused();
  await expect(live).toHaveAttribute('aria-current', 'page');
  await expect(live).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('ArrowDown');
  const catchup = nav.getByRole('link', { name: 'Catch-up', exact: true });
  await expect(catchup).toHaveAttribute('aria-current', 'page');
  await expect(catchup).toBeFocused();
  await page.keyboard.press('ArrowDown');
  const movies = nav.getByRole('link', { name: 'Movies', exact: true });
  await expect(movies).toBeFocused();
  await expect(movies).toHaveAttribute('aria-current', 'page');
  await expect(movies).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('ArrowRight');
  const favorites = page.locator('.categories').getByRole('button', { name: /^Favourites/ });
  await page.keyboard.press('ArrowDown');
  await expect(favorites).toBeFocused();
  await expect(favorites).toHaveAttribute('aria-pressed', 'true');
  await expect(favorites).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowRight');
  const card = page.locator('.poster-grid .card-link:focus');
  await expect(card).toHaveCount(1);
  await expect(card).toHaveCSS('outline-style', 'solid');
  await expect(page.locator('.detail-hero')).toHaveCount(0);
});

test('mockup restores category channel selection and distinguishes active focus', async ({ page }) => {
  await page.goto('/#live');
  const categories = page.locator('.categories');
  const channels = page.locator('.channel-list');
  const sports = categories.getByRole('button', { name: /^Sports/ });
  const news = categories.getByRole('button', { name: /^News/ });
  await sports.click();
  const first = channels.locator('.channel-row > button:first-child').first();
  const second = channels.locator('.channel-row > button:first-child').nth(1);
  await expect(first).toHaveAttribute('aria-current', 'true');
  await first.focus();
  await page.keyboard.press('ArrowDown');
  const label = await second.textContent();
  await expect(second).toBeFocused();
  await expect(second).toHaveAttribute('aria-current', 'true');
  await expect(second).toHaveCSS('outline-style', 'none');
  await news.click();
  await expect(channels.locator('.channel-row > button:first-child').first()).toHaveAttribute('aria-current', 'true');
  await sports.click();
  await expect(channels.locator('button[aria-current="true"]')).toHaveText(label);
});

test('catalog title menus expose movie and series tools', async ({ page }) => {
  await page.goto('/#movies');
  await page.locator('.poster-grid .card-link').first().click({ button: 'right' });
  const menu = page.getByRole('dialog');
  await expect(menu.getByRole('button', { name: 'Download movie' })).toBeEnabled();
  await expect(menu.getByRole('button', { name: /Mark movie/ })).toBeEnabled();
  await menu.getByRole('button', { name: 'Title information' }).click();
  await expect(menu.locator('.title-info-meta')).toContainText('Movie');
  await page.keyboard.press('Escape');
  await page.goto('/#series');
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await page.locator('.row-main').first().click({ button: 'right' });
  await expect(menu.getByRole('button', { name: /Watch Next/ })).toBeEnabled();
  await expect(menu.getByRole('button', { name: 'Resume', exact: true })).toBeEnabled();
  await expect(menu.getByRole('button', { name: /Mark series/ })).toBeEnabled();
});

test('series navigation includes the season toolbar in both directions', async ({ page }) => {
  for (const layout of ['', '?layout=tv']) {
    await page.goto('/' + layout + '#series/stranger');
    const episodes = page.locator('.episode-list .episode > button:first-child');
    const seasonMenu = page.locator('.season-actions button:enabled');
    const showMenu = page.locator('.detail-hero .actions button:enabled');
    const back = page.locator('.heading.with-back .icon-button');
    const originalFirst = await episodes.first().textContent();
    await episodes.nth(1).focus();
    await page.keyboard.press('ArrowUp');
    await expect(episodes.first()).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(seasonMenu.first()).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(seasonMenu.nth(1)).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('button', { name: 'Refresh season', exact: true })).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(seasonMenu.nth(3)).toBeFocused();
    await expect(seasonMenu.nth(3)).toHaveText('Oldest first');
    await expect(page.locator('.season-list > button').first()).toContainText('Season 4');
    await expect(episodes.first()).toContainText('9.');
    await page.keyboard.press('Enter');
    await expect(seasonMenu.nth(3)).toHaveText('Newest first');
    await expect(page.locator('.season-list > button').first()).toContainText('Season 1');
    await expect(episodes.first()).toContainText('1.');
    const moreInfo = page.locator('.detail-hero .synopsis-toggle');
    await page.keyboard.press('ArrowUp');
    await expect(moreInfo).toBeFocused();
    await expect(moreInfo).toHaveText('Show more');
    await page.keyboard.press('Enter');
    await expect(moreInfo).toHaveText('Show less');
    await expect(moreInfo).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(showMenu.first()).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(back).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(showMenu.first()).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(moreInfo).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(moreInfo).toHaveText('Show more');
    await page.keyboard.press('ArrowDown');
    await expect(seasonMenu.nth(3)).toBeFocused();
    await page.keyboard.press('ArrowDown');
    // Retrace to the previously focused episode even after reversing order.
    await expect(episodes.filter({ hasText: originalFirst! })).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(episodes.nth(await episodes.count() - 2)).toBeFocused();
  }
});

test('held arrows clamp grids and episode lists, while a tap can leave', async ({ page }) => {
  for (const layout of ['', '?layout=tv']) {
    await page.goto('/' + layout + '#movies');
    const cards = page.locator('.poster-grid .card-link');
    const first = cards.first();
    await first.focus();
    try {
      for (let i = 0; i < 8; i++) await page.keyboard.down('ArrowUp');
      await expect(first).toBeFocused();
    } finally { await page.keyboard.up('ArrowUp'); }
    await expect(first).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.locator('.heading :focus')).toHaveCount(1);
    await page.goto('/' + layout + '#series/stranger');
    const episodes = page.locator('.episode-list .episode > button:first-child');
    await episodes.first().focus();
    try {
      for (let i = 0; i < 10; i++) await page.keyboard.down('ArrowDown');
      await expect(episodes.last()).toBeFocused();
    } finally { await page.keyboard.up('ArrowDown'); }
    try {
      for (let i = 0; i < 10; i++) await page.keyboard.down('ArrowUp');
      await expect(episodes.first()).toBeFocused();
    } finally { await page.keyboard.up('ArrowUp'); }
    await expect(episodes.first()).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.locator('.season-actions button:enabled').first()).toBeFocused();
  }
});

test('reverse navigation follows the most recent season or episode branch', async ({ page }) => {
  for (const layout of ['', '?layout=tv']) {
    await page.goto('/' + layout + '#series/stranger');
    const season = page.locator('.season-list > button').first();
    const refresh = page.getByRole('button', { name: 'Refresh episodes', exact: true });
    const info = page.locator('.synopsis-toggle');
    const show = page.locator('.detail-hero .actions button:enabled');
    const back = page.locator('.heading.with-back .icon-button');
    const episode = page.locator('.episode-list .episode > button:first-child').first();
    const sort = page.getByRole('button', { name: 'Oldest first', exact: true });
    await season.click();
    await season.focus();
    await page.keyboard.press('ArrowUp');
    await expect(refresh).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(info).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(show.first()).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(show.nth(1)).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(back).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(show.nth(1)).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(info).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(refresh).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(season).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(episode).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.locator('.season-actions button:enabled').first()).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('button', { name: 'Refresh season', exact: true })).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(sort).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(info).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await expect(back).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(info).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(sort).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(episode).toBeFocused();
  }
});

test('browse header returns to the original content on every media screen', async ({ page }) => {
  for (const layout of ['', '?layout=tv']) {
    for (const route of ['movies', 'series', 'youtube', 'live']) {
      await page.goto('/' + layout + '#' + route);
      const content = page.locator(route === 'live' ? '.channel-list .channel-row > button:first-child' : '.poster-grid .card-link').first();
      await content.focus();
      await page.keyboard.press('ArrowUp');
      const header = page.locator('.heading [data-browse-toolbar]');
      const sort = header.getByRole('button', { name: /^Sort:/ });
      await expect(sort).toBeFocused();
      const search = header.getByRole('searchbox');
      await expect(search).toHaveCount(0);
      await header.getByRole('button', { name: /^(Filter |Search videos)/ }).click();
      await expect(search).toBeFocused();
      await expect(header.locator('button:enabled,input:enabled').last()).toHaveAccessibleName('Close search');
      expect(await search.evaluate(el => {
        const tools = el.closest('.tools')!;
        const group = tools.querySelector('.browse-actions')!.getBoundingClientRect();
        const rect = el.closest('.filter')!.getBoundingClientRect();
        const bounds = tools.getBoundingClientRect();
        return Math.abs(rect.right - bounds.right) <= 2 &&
          ((rect.left >= group.right - 2 && rect.left - group.right <= 10) ||
            (rect.top >= group.bottom - 2 && Math.abs(group.right - bounds.right) <= 2));
      })).toBe(true);
      await sort.focus();
      await page.keyboard.press('ArrowLeft');
      await page.keyboard.press('ArrowRight');
      await expect(sort).toBeFocused();
      await page.keyboard.press('ArrowDown');
      await expect(content).toBeFocused();
    }
  }
});

test('YouTube channel icons and Watch Next popup match the shared UI', async ({ page }) => {
  await page.goto('/?layout=tv#youtube/Veritasium');
  const subscription = page.locator('.subscriptions button').filter({ hasText: 'Veritasium' });
  const video = page.locator('.youtube-feed .card-link').first();
  const actions = page.getByRole('group', { name: 'Channel actions' });
  await expect(actions.locator('svg').first()).toHaveCSS('color', 'rgb(239, 68, 68)');
  await subscription.focus();
  await page.keyboard.press('ArrowRight');
  await expect(video).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(actions.getByRole('button', { name: 'Add channel to favourites' })).toBeFocused();
  await actions.getByRole('button', { name: 'Mark latest watched' }).click();
  await expect(actions.getByRole('button', { name: 'Mark latest unwatched' })).toBeVisible();
  await actions.getByRole('button', { name: 'Mark latest unwatched' }).click();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  const card = page.getByRole('region', { name: 'Watch Next' }).locator('.card-link', { hasText: 'The science of light' });
  await card.click({ button: 'right' });
  const dialog = page.getByRole('dialog', { name: 'The science of light' });
  await expect(dialog.locator('footer button')).toHaveCount(3);
  await expect(dialog.getByRole('button', { name: 'Mark latest watched' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Go to video', exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: 'Remove from Watch Next' }).click();
  await expect(card).toHaveCount(0);
  await page.goto('/?layout=tv#youtube/Veritasium');
  await actions.getByRole('button', { name: 'Add to Watch Next' }).click();
  await expect(actions.getByRole('button', { name: 'Add to Watch Next' })).toHaveCount(0);
});

test('live recording uses the same record and stop controls as production', async ({ page }) => {
  await page.goto('/#live/sky');
  const record = page.getByRole('button', { name: 'Start recording', exact: true });
  await expect(record.locator('[data-icon="record"]')).toBeVisible();
  await record.click();
  const stop = page.getByRole('button', { name: 'Stop recording', exact: true });
  await expect(stop.locator('[data-icon="stop-recording"]')).toBeVisible();
  await stop.click();
  await expect(stop).toHaveCount(0);
});

test('category dialog uses a full inset focus ring and immediate save in both layouts', async ({ page }) => {
  for (const layout of ['', '?layout=tv']) {
    await page.goto('/' + layout + '#movies');
    await page.getByRole('button', { name: 'Edit categories' }).click();
    const editor = page.getByRole('dialog', { name: 'Edit categories' });
    const checkbox = editor.getByRole('checkbox').first();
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
    const before = await checkbox.isChecked();
    await page.keyboard.press('Space');
    await expect(checkbox).toBeChecked({ checked: !before });
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Edit categories' }).click();
    await expect(checkbox).toBeChecked({ checked: !before });
    await editor.getByRole('button', { name: 'Done', exact: true }).click();
  }
});

test('YouTube subscription menus apply watch from this video by publication order', async ({page}) => {
  await page.goto('/#youtube');
  const feed = page.locator('.youtube-feed');
  const channel = page.locator('.subscriptions button').filter({hasText:'Veritasium'});
  const menu = page.getByRole('dialog');
  await channel.click({button:'right'});
  await expect(menu.getByRole('button', {name:'Add channel to favourites'})).toBeEnabled();
  await page.keyboard.press('Escape');
  await channel.click();
  await feed.locator('.card-link').filter({hasText:'An unexpected discovery'}).click({button:'right'});
  await menu.getByRole('button', {name:'Watch from this video'}).click();
  await expect(feed.locator('.card-link').filter({hasText:'The science of light'}).getByRole('img', { name: 'Watched' })).toHaveCount(0);
  await expect(feed.locator('.card-link').filter({hasText:'An unexpected discovery'}).getByRole('img', { name: 'Watched' })).toHaveCount(0);
  await expect(feed.locator('.card-link').filter({hasText:'Understanding infinity'}).getByRole('img', { name: 'Watched' })).toBeVisible();
  await page.goto('/#home');
  await expect(page.getByRole('region', {name:'Watch Next'}).getByRole('button', {name:/An unexpected discovery/})).toBeVisible();
});

test('YouTube aggregate views show one latest upload per channel and no video favourites', async ({page}) => {
  await page.goto('/#youtube');
  const feed=page.locator('.youtube-feed');
  await expect(feed.locator('.card-link').filter({hasText:'The science of light'})).toBeVisible();
  await expect(feed.locator('.card-link').filter({hasText:'An unexpected discovery'})).toHaveCount(0);
  await page.locator('.subscriptions button').filter({hasText:'Veritasium'}).click();
  await expect(feed.locator('.card-link').filter({hasText:'An unexpected discovery'})).toBeVisible();
  await page.getByRole('button',{name:'Add channel to favourites',exact:true}).click();
  await page.getByRole('button',{name:'Mark latest watched',exact:true}).click();
  await page.locator('.subscriptions button').filter({hasText:'Favourites'}).click();
  await expect(feed.locator('.card-link')).toHaveCount(1);
  await page.getByRole('button',{name:'Unwatched only',exact:true}).click();
  await expect(feed.locator('.card-link')).toHaveCount(0);
});


test('favorite removal keeps focus inside the list until it is empty', async ({page}) => {
  await page.goto('/?layout=tv#favorites');
  const rows=page.locator('[data-browse-pane="library"] .rows .row');
  await expect(rows.first()).toBeVisible();
  while(await rows.count()>1){
    const first=rows.first(), next=await rows.nth(1).locator('.row-main').textContent();
    await first.locator('.row-main').focus();
    await first.locator('button.favorite').click();
    await expect(rows.first().locator('.row-main')).toHaveText(next);
    await expect(rows.first().locator('.row-main')).toBeFocused();
  }
  await rows.first().locator('.row-main').focus();
  await rows.first().locator('button.favorite').click();
  await expect(rows).toHaveCount(0);
  await expect(page.locator('.library-tabs button:focus, .heading button:focus, .sidebar nav a:focus')).toHaveCount(1);
});

test('recently played defaults, sort dialog focus, dismiss Continue Watching and start watching from episode', async ({ page }) => {
  await page.goto('/#series');
  const sortButton = page.getByRole('button', { name: /^Sort:/ });
  await expect(sortButton).toHaveAttribute('aria-label', 'Sort: Recently played');
  await sortButton.click();
  const dialog = page.getByRole('dialog', { name: 'Sort titles' });
  await expect(dialog.getByRole('button', { name: 'Recently played' })).toBeFocused();
  await dialog.getByRole('button', { name: 'Last update (newest first)' }).click();
  await sortButton.click();
  await expect(dialog.getByRole('button', { name: 'Last update (newest first)' })).toBeFocused();
  await dialog.getByRole('button', { name: 'Recently played' }).click();
  const titles = page.locator('.poster-grid .card-link strong');
  await expect(titles.nth(0)).toHaveText('The Expanse');
  await expect(titles.nth(1)).toHaveText('Breaking Bad');
  await expect(titles.nth(2)).toHaveText('Stranger Things');
  // Unplayed non-favorites keep the chosen Last update fallback order (Westworld before Game of Thrones).
  await expect(titles.nth(3)).toHaveText('Westworld');

  await page.goto('/#live/sky');
  await expect(page.getByRole('button', { name: 'Sort: Recently played' })).toBeVisible();
  await page.goto('/#youtube');
  await expect(page.getByRole('button', { name: 'Sort: Recently played' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'true');

  await page.goto('/#home');
  await page.getByRole('region', { name: 'Continue Watching' }).locator('.card-link', { hasText: 'Dune' }).click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Dune' }).getByRole('button', { name: 'Go to movie', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Dune', exact: true }).first()).toBeVisible();

  await page.goto('/#home');
  await page.getByRole('region', { name: 'Watch Next' }).locator('.card-link', { hasText: 'Westworld' }).click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Westworld' }).getByRole('button', { name: 'Go to episode', exact: true }).click();
  await expect(page.getByRole('button', { name: /Season 2 / })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('[data-episode-id="westworld-s2e4"] button').first()).toBeFocused();

  await page.goto('/#home');
  await page.getByRole('region', { name: 'Watch Next' }).locator('.card-link', { hasText: 'A new way to see calculus' }).click({ button: 'right' });
  await page.getByRole('dialog', { name: 'A new way to see calculus' }).getByRole('button', { name: 'Go to video', exact: true }).click();
  await expect(page.locator('.youtube-feed [data-focus-id="calculus"]')).toBeFocused();

  await page.goto('/#home');
  const continueShelf = page.getByRole('region', { name: 'Continue Watching' });
  const breakingCard = continueShelf.locator('.card-link', { hasText: 'Breaking Bad' });
  await breakingCard.click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Breaking Bad' }).getByRole('button', { name: 'Go to episode', exact: true }).click();
  await expect(page.getByRole('button', { name: /Season 4 / })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('[data-episode-id="breaking-s4e6"] button').first()).toBeFocused();

  await page.goto('/#home');
  await breakingCard.click({ button: 'right' });
  await page.getByRole('button', { name: 'Remove from Continue Watching' }).click();
  await expect(breakingCard).toHaveCount(0);
  await page.reload();
  await expect(breakingCard).toHaveCount(0);

  await page.goto('/#series/stranger');
  await page.getByRole('button', {name: /^Season 3 /}).click();
  const ep3 = page.getByRole('button', {name: /The Case of the Missing Lifeguard/}).first();
  await ep3.click({ button: 'right' });
  const epDialog = page.getByRole('dialog', { name: 'The Case of the Missing Lifeguard' });
  await expect(epDialog.getByRole('button', { name: 'Play from beginning' })).toHaveCount(0);
  await epDialog.getByRole('button', { name: 'Watch from this episode' }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page).toHaveURL(/#series\/stranger$/);

  const episodes = page.locator('.episode-list .episode');
  await expect(episodes.nth(0).getByRole('button', { name: /Mark .* watched/ })).toHaveAttribute('aria-pressed', 'false');
  await expect(episodes.nth(1).getByRole('button', { name: /Mark .* watched/ })).toHaveAttribute('aria-pressed', 'false');
  await expect(episodes.nth(2).getByRole('button', { name: /Mark .* unwatched/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(episodes.nth(3).getByRole('button', { name: /Mark .* unwatched/ })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: /^Season 2 / }).click();
  await expect(episodes.first().getByRole('button', { name: /Mark .* unwatched/ })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: /^Season 4 / }).click();
  await expect(episodes.first().getByRole('button', { name: /Mark .* watched/ })).toHaveAttribute('aria-pressed', 'false');
  await page.goto('/#home');
  await expect(page.getByRole('region', { name: 'Watch Next' }).locator('.card-link', { hasText: 'Stranger Things' })).toBeVisible();
});


test('remote settings start disabled and expose opt-in controls', async ({page}) => {
  await page.goto('/#settings');
  await page.getByRole('button', {name:'Remote control', exact:true}).click();
  const panel = page.locator('.remote-settings');
  for (const size of [{ width: 1280, height: 720 }, { width: 1920, height: 1080 }]) {
    await page.setViewportSize(size);
    const actions = panel.locator('.remote-setting-row > .button');
    const positions = await actions.evaluateAll(nodes => nodes.map(node => Math.round(node.getBoundingClientRect().right)));
    expect(new Set(positions).size).toBe(1);
    const nameInput = panel.getByRole('textbox', { name: 'TV name' });
    const saveName = panel.getByRole('button', { name: 'Save name' });
    const [inputBox, saveBox] = await Promise.all([panel.locator('.remote-name-field').boundingBox(), saveName.boundingBox()]);
    expect(inputBox).not.toBeNull(); expect(saveBox).not.toBeNull();
    expect(Math.abs(inputBox!.y + inputBox!.height / 2 - (saveBox!.y + saveBox!.height / 2))).toBeLessThan(1);
    expect(Math.round(saveBox!.x - inputBox!.x - inputBox!.width)).toBe(10);
  }
  await expect(page.getByRole('button',{name:'Enable remote control'})).toBeVisible();
  await expect(page.getByText('Not connected', {exact:true})).toBeVisible();
  const nameInput = panel.getByRole('textbox', { name: 'TV name' });
  const inputBackground = await panel.locator('.remote-name-field').evaluate(node => getComputedStyle(node).backgroundColor);
  expect(inputBackground).not.toBe('rgb(239, 239, 239)');
  await nameInput.focus();
  expect(await panel.locator('.remote-name-field').evaluate(node => getComputedStyle(node).boxShadow)).not.toBe('none');
  await page.getByRole('button',{name:'Enable remote control'}).click();
  await expect(page.getByRole('button',{name:'Disable',exact:true})).toBeVisible();
  await expect(page.getByRole('button',{name:'Disable',exact:true})).toBeFocused();
  await expect(page.getByRole('button',{name:'Rotate credential'})).toBeEnabled();
  const boot = page.getByRole('button',{name:'Off',exact:true});
  await boot.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button',{name:'On',exact:true})).toBeFocused();
  const permission = page.getByRole('button',{name:'Open permission settings'});
  await permission.focus();
  await page.keyboard.press('Enter');
  await expect(permission).toBeFocused();
  await page.getByRole('button',{name:'Disable',exact:true}).click();
  await expect(page.getByRole('button',{name:'Enable remote control'})).toBeFocused();
  await expect(page.getByRole('button',{name:'Rotate credential'})).toBeDisabled();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button',{name:'Disable',exact:true})).toBeFocused();
});


test('Home channel history can be cleared using its context menu', async ({ page }) => {
  await page.goto('/#home');
  const shelf = page.getByRole('region', { name: 'Recently Opened Channels' });
  const card = shelf.locator('.card-link').first();
  const count = await shelf.locator('.card-link').count();
  expect(count).toBeGreaterThan(0);
  await card.click({ button: 'right' });
  await page.getByRole('dialog').getByRole('button', { name: 'Remove from Recently Opened Channels' }).click();
  await expect(shelf.locator('.card-link')).toHaveCount(count - 1);
});

test('YouTube mobile library selector shares the category row and uses toolbar icons', async ({page}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/#youtube');
  const library = page.locator('.youtube-tabs > button');
  await expect(library).toHaveText('Subscriptions');
  for (const name of [/^Sort:/, 'Pin favourites', 'Unwatched only', 'Search videos']) {
    await expect(page.getByRole('button',{name}).locator('svg')).toBeVisible();
  }
  await library.click();
  const chooser = page.getByRole('dialog', { name: 'YouTube library' });
  await expect(chooser.getByRole('button', { name: 'Subscriptions', pressed: true })).toBeFocused();
  await chooser.getByRole('button', { name: 'Playlists' }).click();
  await expect(library).toHaveText('Playlists');
  await library.click();
  await expect(chooser.getByRole('button', { name: 'Playlists', pressed: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(library).toBeFocused();
  const all = page.getByRole('button',{name:/All playlists/});
  await expect(all).toBeVisible();
  const left = (await library.boundingBox())!;
  const right = (await all.boundingBox())!;
  expect(right.x).toBeGreaterThanOrEqual(left.x + left.width);
  expect(Math.abs(left.y - right.y)).toBeLessThan(5);
  await page.locator('.youtube-feed .card-link').nth(1).click();
  await expect(page.locator('.youtube-feed h3')).toHaveText('Science lectures');
  await expect(page.locator('.youtube-feed .card-link')).toHaveCount(3);
});

test('finishing an episode returns Home with the next episode focused', async ({ page }) => {
  await page.goto('/?layout=tv#video/stranger/S3%20E2');
  const seek = page.getByRole('slider', { name: 'Playback position' });
  await seek.focus();
  await page.keyboard.press('End');
  await expect(page).toHaveURL(/#home$/);
  const next = page.getByRole('region', { name: 'Watch Next' }).locator('.card-link', {hasText: 'Stranger Things'});
  await expect(next).toBeFocused();
  await expect(next).toHaveCSS('outline-style', 'solid');
  await expect(next).toContainText('S3 E3');
});
