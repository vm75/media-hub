import { expect, test } from '@playwright/test';

const views = [
  ['12', 'Profile Management'],
  ['13', ''],
  ['14', 'Portal Management'],
  ['20', 'YouTube'],
];

for (const [reference, section] of views) {
  test(`current management layout matches the frozen mockup: ${section || 'Settings'}`, async ({ page }) => {
    await page.goto('/#settings' + (section ? '/' + encodeURIComponent(section) : ''));
    await expect(page.getByRole('heading', { name: section || 'Settings', exact: true }).last()).toBeVisible();
    // The frozen references predate the version subtitle. Keep the original
    // brand layout for these comparisons. The TV and browser tests check the subtitle.
    await page.addStyleTag({
      content: `
        .sidebar-brand .brand-title { display: contents; line-height: inherit; }
        .sidebar-brand .brand-version { display: none; }
      `,
    });
    await expect(page).toHaveScreenshot(reference + '.png', { maxDiffPixelRatio: .005 });
  });
}


test('deferred library settings cannot be opened through a legacy URL', async ({ page }) => {
  await page.goto('/#settings/Local%20Library');
  await expect(page.getByRole('button', { name: 'Local Library', exact: true })).toBeDisabled();
  await expect(page.getByRole('heading', { name: 'Portal Management', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: '+ Add Folder', exact: true })).toHaveCount(0);
});
