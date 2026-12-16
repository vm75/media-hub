import { expect, test } from '@playwright/test';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

const references = 'references';
const currentBrowseViews = new Map([
  ['live/sky', 'live'],
  ['movies', 'movies'],
  ['series', 'series'],
  ['home', 'home'],
  ['series/stranger', 'series-details'],
  ['catchup/sky', 'catchup'],
  ['youtube', 'youtube'],
  ['youtube/Veritasium', 'youtube-channel'],
]);
const browseReferenceFont = (await Promise.all([
  ['Regular', 400], ['Bold', 700],
].map(async ([name, weight]) => {
  const bytes = await readFile(new URL(`../../apps/web-ui/src/fonts/LiberationSans-${name}.ttf`, import.meta.url));
  return `@font-face { font-family: BrowseReference; src: url(data:font/ttf;base64,${bytes.toString('base64')}); font-weight: ${weight}; }`;
}))).join('\n') + '\n:root { font-family: BrowseReference, Arial, sans-serif; }';
const screens = (await readdir(references)).filter(name => /^\d\d /.test(name)).sort();
const routes = [
  'home', 'live/sky', 'movies', 'movies/oppenheimer', 'series', 'series/stranger',
  'video/stranger/S3%20E2%20%C2%B7%20The%20Mall%20Rats', 'search/dune', 'favorites', 'history', 'categories',
  'settings/Profile%20Management', 'settings', 'settings/Portal%20Management', 'catchup/sky', 'catch-player/sky/3/5', 'downloads',
  'youtube', 'youtube/Veritasium', 'settings/YouTube', 'pair', 'youtube-player/light',
];
const modals = [
  ['Category settings/Live TV.png', 'live/sky', 'Edit categories'],
  ['Category settings/Movies.png', 'movies', 'Edit categories'],
  ['Category settings/TV Series.png', 'series', 'Edit categories'],
  ['Download confirmation/Season.png', 'series/stranger', 'Download season 3'],
  ['YouTube/Connect Google account.png', 'settings/YouTube', 'Connect Google'],
];

test('capture and compare every export', async ({ page }, info) => {
  test.setTimeout(120_000);
  expect(screens).toHaveLength(routes.length);
  const output = info.outputPath('visual');
  await mkdir(output, { recursive: true });
  await page.clock.install();
  const results = [];
  for (const [index, [file, route, modal]] of [...screens.map((file, index) => [file, routes[index], '']), ...modals].entries()) {
    await page.goto('/#home');
    await page.evaluate(() => localStorage.clear());
    await page.reload();
    await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
    if ([6, 15, 21].includes(index)) {
      await page.evaluate(index => {
        const key = 'media-hub-mockup-v1';
        const data = JSON.parse(localStorage.getItem(key)!);
        data.paired = index === 21;
        data.profiles[0].progress.stranger = 1595 / 3007;
        data.profiles[0].progress.light = 612 / 1458;
        data.profiles[0].progress['catch-sky-3-5'] = 2736 / 7200;
        localStorage.setItem(key, JSON.stringify(data));
      }, index);
    }
    await page.goto('/?capture=' + index + '#' + route);
    await expect(page.locator('h1')).toBeVisible();
    if (index === 21) await expect(page.getByRole('heading', { name: 'Up next' })).toBeVisible();
    if (modal) {
      if (modal === 'Connect Google') await page.getByRole('button', { name: 'Disconnect', exact: true }).click();
      if (modal === 'Download season 3') await page.getByRole('button', {name: /^Season 3 /}).click();
      await page.getByRole('button', { name: modal, exact: true }).click();
      await expect(page.getByRole('dialog')).toBeVisible();
      await page.mouse.move(0, 0);
    }
    await page.addStyleTag({ content: browseReferenceFont });
    await page.evaluate(() => document.fonts.ready);
    const browse = currentBrowseViews.get(route);
    const current = !modal ? browse : browse && modal === 'Edit categories' ? 'category-' + browse : undefined;
    const screenshot = modal ? await page.getByRole('dialog').screenshot() : await page.screenshot();
    const reference = current ? join('current', current + '.png') : file;
    if (['all', 'changed'].includes(info.config.updateSnapshots)) {
      await writeFile(join(references, file), screenshot);
      if (current) await writeFile(join(references, reference), screenshot);
    }
    const expected = await readFile(join(references, reference));
    const label = String(index + 1).padStart(2, '0');
    await writeFile(join(output, label + '.png'), screenshot);
    const comparison = await page.evaluate(async ([expected, actual]) => {
      async function load(bytes: string) {
        const image = new Image();
        image.src = 'data:image/png;base64,' + bytes;
        await image.decode();
        return image;
      }

      const [ref, render] = await Promise.all([load(expected), load(actual)]);
      const canvas = document.createElement('canvas');
      const width = Math.max(ref.width, render.width);
      const height = Math.max(ref.height, render.height);
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext('2d')!;
      context.drawImage(ref, 0, 0);
      const before = context.getImageData(0, 0, width, height).data;
      context.clearRect(0, 0, width, height);
      context.drawImage(render, 0, 0);
      const after = context.getImageData(0, 0, width, height).data;
      let different = 0;
      let channelError = 0;
      for (let i = 0; i < before.length; i += 4) {
        const differences = [0, 1, 2].map(offset => Math.abs(before[i + offset] - after[i + offset]));
        if (Math.max(...differences) > 24) different++;
        channelError += differences[0] + differences[1] + differences[2];
      }
      canvas.width = width * 2;
      context.drawImage(ref, 0, 0);
      context.drawImage(render, width, 0);
      return {
        reference: [ref.width, ref.height],
        render: [render.width, render.height],
        changedPercent: Number((100 * different / (width * height)).toFixed(2)),
        meanRgbError: Number((channelError / (width * height * 3)).toFixed(2)),
        pair: canvas.toDataURL('image/png').split(',')[1],
      };
    }, [expected.toString('base64'), screenshot.toString('base64')]);
    const { pair, ...metrics } = comparison;
    await writeFile(join(output, label + '-compare.png'), Buffer.from(pair, 'base64'));
    results.push({ file: reference, current: Boolean(current), ...metrics });
  }
  await page.goto('/#settings/Local%20Library');
  await expect(page.getByRole('heading', { name: 'Local Library' })).toBeVisible();
  await page.screenshot({ path: join(output, 'local-library.png') });
  await writeFile(join(output, 'report.json'), JSON.stringify(results, null, 2));
  await info.attach('visual report', { path: join(output, 'report.json'), contentType: 'application/json' });
  for (const result of results) {
    expect(result.render, result.file).toEqual(result.reference);
    expect(result.changedPercent, result.file).toBeLessThan(1);
  }
});
