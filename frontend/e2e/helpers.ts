import { expect, type Page } from '@playwright/test';

export const DEFAULT_PASSWORD = 'e2e-password';

export function uniqueUsername(prefix: string): string {
	return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`;
}

export async function register(page: Page, username: string, password = DEFAULT_PASSWORD) {
	await page.goto('/register');
	await page.getByLabel('Username').fill(username);
	await page.getByLabel('Password').fill(password);
	await page.getByRole('button', { name: 'Create account' }).click();
	await expect(page).toHaveURL('/');
	await expect(page.getByText(`Hi, ${username}`)).toBeVisible();
}
