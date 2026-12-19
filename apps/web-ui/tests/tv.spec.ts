import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import type { PlayerCommand, PlayerState } from '../src/contracts';

const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));

type Command = (PlayerCommand & { generation: number }) | { type: 'showKeyboard' };
declare global {
  interface Window {
    tvTest: {
      commands: Command[];
      emit: (generation: number, patch: Partial<PlayerState>) => void;
    };
  }
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    window.mediaHubTv = {
      postMessage(message) { window.tvTest.commands.push(JSON.parse(message)); },
    };
    window.tvTest = {
      commands: [],
      emit(generation, patch) {
        const state: PlayerState = {
          status: 'playing', positionMs: 5000, durationMs: 36000, bufferedMs: 16000,
          playWhenReady: true, seekable: true, seekableRange: { startMs: 0, endMs: 36000 },
          muted: false, rate: 1, aspect: 'fit',
          audio: [{ id: '0:0', label: 'English', selected: true }, { id: '1:0', label: 'Spanish', selected: false }],
          subtitles: [{ id: '2:0', label: 'English', selected: false }],
          ...patch,
        };
        window.mediaHubTv?.onmessage?.(new MessageEvent('message', { data: JSON.stringify({ generation, state }) }));
      },
    };
  });
});

const back = (page: Page) => page.evaluate(() => window.mediaHubBack?.());
const commands = (page: Page) => page.evaluate(() => window.tvTest.commands);

test('shows Media Hub branding in the TV fixture', async ({ page }) => {
  await page.goto('/');
  await expect(page).toHaveTitle('Media Hub');
  await expect(page.locator('.sidebar-brand strong')).toHaveText('Media Hub');
  await expect(page.locator('.sidebar-brand .brand-version')).toHaveText(`v${version}`);
});

test('D-pad scrolls a Home shelf and Back restores the exact card and horizontal offset', async ({ page }) => {
  await page.goto('/');
  const shelf = page.getByRole('region', { name: 'Recently Opened Channels' });
  await expect(page.getByRole('link', { name: 'Home', exact: true })).toBeFocused();
  await shelf.locator('.card-link').first().focus();
  for (let index = 0; index < 7; index++) await page.keyboard.press('ArrowRight');
  const rail = shelf.locator('.rail');
  await expect.poll(() => rail.evaluate(node => node.scrollLeft)).toBeGreaterThan(0);
  const focused = shelf.locator('button:focus');
  const card = await focused.getAttribute('data-focus-id');
  expect(card).toBeTruthy();
  // Directional focus starts a smooth scroll. Compare the settled position,
  // not an intermediate animation frame sampled before the route captures it.
  await expect.poll(() => rail.evaluate(async node => {
    const left = node.scrollLeft;
    await new Promise(resolve => setTimeout(resolve, 100));
    return node.scrollLeft === left;
  })).toBe(true);
  const scrollLeft = await rail.evaluate(node => node.scrollLeft);
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Live TV', exact: true })).toBeVisible();
  await expect.poll(() => commands(page)).toContainEqual(expect.objectContaining({ type: 'load', media: expect.objectContaining({ id: card }) }));
  expect(await back(page)).toBe(true);
  await expect(shelf.locator(`[data-focus-id="${card}"]`)).toBeFocused();
  expect(await rail.evaluate(node => node.scrollLeft)).toBe(scrollLeft);
  expect(await back(page)).toBe(false);
});

test('Home D-pad moves vertically between shelves and reaches the sidebar from the left edge', async ({ page }) => {
  await page.goto('/');
  const recent = page.getByRole('region', { name: 'Recently Opened Channels' }).locator('.card-link');
  const resume = page.getByRole('region', { name: 'Continue Watching' }).locator('.card-link');
  const next = page.getByRole('region', { name: 'Watch Next' }).locator('.card-link');
  await recent.first().focus();
  await page.keyboard.press('ArrowUp');
  await expect(recent.first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(resume.first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(next.first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(next.first()).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(resume.first()).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(recent.first()).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(page.getByRole('link', { name: 'Home', exact: true })).toBeFocused();
});

test('Back dismisses a dialog and restores the catalog and its filter', async ({ page }) => {
  await page.goto('/#movies');
  const filter = page.getByRole('searchbox', { name: 'Filter movies' });
  await filter.focus();
  await page.keyboard.press('Enter');
  expect(await commands(page)).toContainEqual({ type: 'showKeyboard' });
  await filter.dispatchEvent('keydown', { key: 'Enter', repeat: true });
  expect((await commands(page)).filter(command => command.type === 'showKeyboard')).toHaveLength(1);
  await expect(filter).toBeFocused();
  await filter.fill('dune');
  const manage = page.getByRole('button', { name: 'Manage Movies categories' });
  await manage.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('dialog').locator(':focus')).toHaveCount(1);
  expect(await back(page)).toBe(true);
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(manage).toBeFocused();
  const card = page.getByRole('button', { name: /Dune: Part Two/ }).filter({ hasText: '2024' });
  await card.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Dune: Part Two', exact: true }).first()).toBeVisible();
  await back(page);
  await expect(filter).toHaveValue('dune');
  await expect(card).toBeFocused();
});

test('native playback drives seeking, tracks, segment undo, fullscreen and session release', async ({ page }) => {
  await page.goto('/#movies/oppenheimer');
  const play = page.getByRole('button', { name: 'Play', exact: true });
  await expect(play).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await commands(page)).find(command => command.type === 'load')).toMatchObject({
    media: { kind: 'progressive', url: 'asset:///media/sample.mp4' },
  });
  const generation = (await commands(page)).find(command => command.type === 'load')!.generation;
  await page.evaluate(g => window.tvTest.emit(g, {}), generation);
  await expect(page.getByRole('slider')).toHaveValue('5');
  await page.evaluate(g => window.tvTest.emit(g - 1, { positionMs: 22000 }), generation);
  await expect(page.getByRole('slider')).toHaveValue('5');

  await page.getByRole('slider').focus();
  await page.keyboard.press('ArrowRight');
  await page.getByRole('button', { name: 'Forward 10 seconds' }).click();
  await page.getByRole('button', { name: 'Mute', exact: true }).click();
  await page.getByRole('button', { name: 'Fullscreen', exact: true }).first().click();
  await expect.poll(() => commands(page)).toContainEqual(expect.objectContaining({
    type: 'setVideoBounds', bounds: expect.objectContaining({ x: 0, y: 0, width: 1440, height: 810 }),
  }));
  await page.getByRole('button', { name: 'Playback settings' }).click();
  await page.getByRole('combobox', { name: 'Audio track' }).focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('combobox', { name: 'Subtitle track' })).toBeFocused();
  await page.getByRole('combobox', { name: 'Audio track' }).selectOption({ label: 'Spanish' });
  await page.getByRole('combobox', { name: 'Subtitle track' }).selectOption({ label: 'English' });
  expect(await commands(page)).toEqual(expect.arrayContaining([
    { generation, type: 'seekBy', value: 5000 },
    { generation, type: 'seekBy', value: 10000 },
    { generation, type: 'setMute', value: true },
    { generation, type: 'setFullscreen', value: true },
    { generation, type: 'selectAudioTrack', id: '1:0' },
    { generation, type: 'selectSubtitleTrack', id: '2:0' },
  ]));
  await page.getByRole('button', { name: 'Skip test segment' }).click();
  await page.evaluate(g => window.tvTest.emit(g, { positionMs: 8200 }), generation);
  const undo = page.getByRole('button', { name: 'Undo segment skip' });
  await expect(undo).toBeVisible();
  await undo.click();
  expect(await commands(page)).toEqual(expect.arrayContaining([
    { generation, type: 'seekTo', value: 13000 },
    { generation, type: 'seekTo', value: 8000 },
  ]));

  await back(page);
  await expect(page.getByRole('combobox', { name: 'Audio track' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Playback settings' })).toBeFocused();
  await back(page);
  await expect(page.locator('.tv-fullscreen')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Fullscreen', exact: true }).first()).toBeFocused();
  await back(page);
  await expect.poll(() => commands(page)).toContainEqual({ generation, type: 'dispose' });
  await expect(page.getByRole('heading', { name: 'Oppenheimer', exact: true }).first()).toBeVisible();
  await expect(page.getByRole('button', { name: /^(Play|Resume)$/ })).toBeFocused();
});

test('live fullscreen hides the guide and Back restores the same playback session', async ({ page }) => {
  await page.goto('/#live/sky');
  await expect.poll(() => commands(page)).toContainEqual(expect.objectContaining({ type: 'load' }));
  const fullscreen = page.getByRole('button', { name: 'Fullscreen', exact: true });
  await fullscreen.focus();
  await page.keyboard.press('Enter');
  const exit = page.getByRole('button', { name: 'Exit fullscreen' });
  await expect(exit).toBeFocused();
  await expect(page.locator('.live-page h1')).toBeHidden();
  await expect(page.locator('.sidebar')).toBeHidden();
  await expect(page.locator('.live-video')).toBeVisible();
  await expect.poll(() => commands(page)).toContainEqual(expect.objectContaining({
    type: 'setVideoBounds', bounds: expect.objectContaining({ x: 0, y: 0, width: 1440, height: 810 }),
  }));
  await page.getByRole('button', { name: 'Mute', exact: true }).focus();
  expect(await back(page)).toBe(true);
  await expect(page.getByRole('heading', { name: 'Live TV', exact: true })).toBeVisible();
  await expect(page.locator('.sidebar')).toBeVisible();
  await expect(fullscreen).toBeFocused();
  await expect.poll(async () => (await commands(page)).filter(command => command.type === 'setVideoBounds').at(-1)).toMatchObject({
    bounds: { height: 285 },
  });
  expect((await commands(page)).filter(command => ['load', 'stop', 'dispose'].includes(command.type))).toHaveLength(1);
});

test('live fixtures switch generations and recover through the error overlay', async ({ page }) => {
  await page.goto('/#live/sky');
  await expect.poll(async () => (await commands(page)).find(command => command.type === 'load')).toMatchObject({
    media: { kind: 'hls', url: 'asset:///media/sample.m3u8' },
  });
  await page.locator('.channel-row button').filter({ hasText: 'BBC One HD' }).first().click();
  await expect.poll(async () => (await commands(page)).filter(command => command.type === 'load').at(-1)).toMatchObject({
    media: { kind: 'hls', url: expect.stringMatching(/^https:/) },
  });
  const loads = (await commands(page)).filter(command => command.type === 'load');
  await page.evaluate(([old, current]) => {
    window.tvTest.emit(old, { status: 'playing' });
    window.tvTest.emit(current, { status: 'error', error: 'Network interrupted' });
  }, loads.map(command => command.generation));
  await expect(page.getByRole('alert')).toContainText('Network interrupted');
  await page.getByRole('button', { name: 'Retry' }).click();
  expect(await commands(page)).toContainEqual({ generation: loads[1].generation, type: 'retry' });
  await page.goto('/?next#youtube-player/light');
  await expect(page.getByText('YouTube playback is unavailable in this fixture build.')).toBeVisible();
  expect(await commands(page)).toHaveLength(0);
});

test('preview places sort and pin next to both view buttons in the top toolbar', async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 540 });
  for (const route of ['movies','series','live']) {
    await page.goto('/#' + route);
    const group = page.locator('.heading .tools').getByRole('group', { name: 'Browse actions' });
    await expect(group.getByRole('button', { name: 'List view' })).toBeVisible();
    await expect(group.getByRole('button', { name: 'Grid view' })).toBeVisible();
    await expect(group.getByRole('button', { name: /Sort:/ })).toBeVisible();
    await expect(group.getByRole('checkbox', { name: 'Pin favourites' })).toBeChecked();
    expect(await group.evaluate(node => {
      const centers = [...node.querySelectorAll(':scope > button, :scope > label')].map(el => {
        const r = el.getBoundingClientRect(); return r.top + r.height / 2;
      });
      return Math.max(...centers) - Math.min(...centers);
    })).toBeLessThanOrEqual(2);
    await expect(page.locator('.browse-layout .sort')).toHaveCount(0);
  }
});
