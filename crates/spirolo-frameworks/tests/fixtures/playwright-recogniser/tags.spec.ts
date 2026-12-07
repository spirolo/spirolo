import { test } from '@playwright/test';

test('checkout @smoke', { tag: ['@payments', '@slow'] }, async () => {});

test('profile', { tag: '@account' }, async () => {});

test('settings', { 'tag': '@account' }, async () => {});

test('email @ home', async () => {});

test('no tags here', async () => {});
