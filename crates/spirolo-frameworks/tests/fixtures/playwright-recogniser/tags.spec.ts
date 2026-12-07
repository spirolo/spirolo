import { test } from '@playwright/test';

test('checkout @smoke', { tag: ['@payments', '@slow'] }, async () => {});

test('profile', { tag: '@account' }, async () => {});

test('settings', { 'tag': '@account' }, async () => {});

test('email @ home', async () => {});

test('no tags here', async () => {});

test('login @auth', { tag: '@smoke' }, async () => {});

test('search @smoke', { tag: '@smoke' }, async () => {});
