import { expect, test } from '@playwright/test';
import { register, uniqueUsername } from './helpers';

test('user can take a quiz and review the result in history', async ({ page }) => {
	const username = uniqueUsername('quiz');
	await register(page, username);

	await expect(page.locator('.quiz-list .card').first()).toBeVisible();
	const card = page.locator('.quiz-list .card').first();
	const quizTitle = (await card.locator('h2').innerText()).trim();
	await card.locator('a.quiz-link').click();
	await expect(page).toHaveURL(/\/quiz\/[0-9a-f-]+$/);
	await expect(page.getByRole('heading', { name: quizTitle })).toBeVisible();

	const fieldsets = page.locator('form fieldset');
	const count = await fieldsets.count();
	expect(count).toBeGreaterThan(0);
	for (let i = 0; i < count; i++) {
		await fieldsets.nth(i).locator('input[type="radio"]').first().check();
	}
	await page.getByRole('button', { name: 'Submit answers' }).click();
	await expect(page.locator('.result .score')).toContainText('You scored');
	await expect(page.getByRole('link', { name: 'Permalink to this review' })).toBeVisible();

	await page.getByRole('link', { name: 'View my history' }).click();
	await expect(page).toHaveURL('/history');
	await expect(page.getByRole('heading', { name: 'My Score History' })).toBeVisible();

	const firstRow = page.locator('tbody tr').first();
	await expect(firstRow).toContainText(quizTitle);
	await expect(firstRow).toContainText('/');
	await firstRow.getByRole('link', { name: 'Review' }).click();
	await expect(page).toHaveURL(/\/attempts\/[0-9a-f-]+$/);
	await expect(page.getByRole('heading', { name: quizTitle })).toBeVisible();
	await expect(page.getByText(/Score:/)).toBeVisible();
});

test('logged-in user can generate a practice quiz', async ({ page }) => {
	const username = uniqueUsername('gen');
	await register(page, username);

	const subjectSelect = page.locator('#gen-subject');
	await expect(subjectSelect).toBeVisible();
	await page.locator('#gen-size').fill('2');
	await page.getByRole('button', { name: 'Generate practice quiz' }).click();

	await expect(page).toHaveURL(/\/quiz\/[0-9a-f-]+$/);
	await expect(page.getByRole('heading', { name: /Random Mix/ })).toBeVisible();
	await expect(page.locator('form fieldset')).toHaveCount(2);
});
