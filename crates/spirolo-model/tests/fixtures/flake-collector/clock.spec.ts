import { expect, test } from '@playwright/test'

test('the page shows the day its clock is fixed to', async ({ page }) => {
  await page.clock.install({ time: new Date('2024-02-02T08:00:00') })
  await page.clock.setFixedTime(new Date('2024-02-02T10:00:00'))
  await page.setContent('<p></p>')
  expect(await page.evaluate(() => new Date().getDate())).toBe(2)
})
