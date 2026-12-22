import { expect, test } from '@playwright/test';
import { DEFAULT_PASSWORD, register, uniqueUsername } from './helpers';

test('anonymous visitor sees quizzes on the home page', async ({ page }) => {
	await page.goto('/');
	await expect(page.getByRole('heading', { name: 'Oobleck' })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Log in' })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Register' })).toBeVisible();
	await expect(page.locator('.quiz-list .card').first()).toBeVisible();
	await expect(page.getByRole('button', { name: 'Download PDF' })).toHaveCount(0);
});

test('user can register, log out, and log back in', async ({ page }) => {
	const username = uniqueUsername('auth');
	await register(page, username);
	await expect(page.locator('#gen-subject')).toBeVisible();

	await page.getByRole('button', { name: 'Log out' }).click();
	await expect(page.getByRole('link', { name: 'Log in' })).toBeVisible();
	await expect(page.locator('#gen-subject')).toHaveCount(0);

	await page.getByRole('link', { name: 'Log in' }).click();
	await expect(page).toHaveURL('/login');
	await page.getByLabel('Username').fill(username);
	await page.getByLabel('Password').fill('wrong-password');
	await page.getByRole('button', { name: 'Log in' }).click();
	await expect(page.getByText('invalid username or password')).toBeVisible();

	await page.getByLabel('Password').fill(DEFAULT_PASSWORD);
	await page.getByRole('button', { name: 'Log in' }).click();
	await expect(page).toHaveURL('/');
	await expect(page.getByText(`Hi, ${username}`)).toBeVisible();
});
