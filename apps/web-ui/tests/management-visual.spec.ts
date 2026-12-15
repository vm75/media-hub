import { expect, test } from '@playwright/test';

const views = [
  ['12', 'Profile Management'],
  ['13', ''],
  ['14', 'Portal Management'],
  ['20', 'YouTube'],
  ['local-library', 'Local Library'],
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
