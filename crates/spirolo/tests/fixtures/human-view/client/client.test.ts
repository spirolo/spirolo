import { describe, expect, it, vi } from 'vitest';
import { fakeProvider } from '../testing/providers';
import { welcomeMessage } from '../testing/messages';
import { MailClient } from '../client';

vi.mock('../providers/smtp', () => ({ connect: vi.fn() }));
vi.mock('../templates/cache', () => ({ cached: vi.fn() }));

describe('MailClient', () => {
  it('sends through the first provider that accepts', async () => {
    const first = fakeProvider('first', [{ ok: true, status: 200 }]);
    const client = new MailClient([first]);
    await expect(client.send(welcomeMessage)).resolves.toBe('first');
    expect(first.send).toHaveBeenCalledTimes(1);
  });

  it('falls back to the next provider after a server error', async () => {
    const first = fakeProvider('first', [
      { ok: false, status: 503 },
      { ok: false, status: 503 },
      { ok: false, status: 503 },
    ]);
    const second = fakeProvider('second', [{ ok: true, status: 200 }]);
    const client = new MailClient([first, second]);
    await expect(client.send(welcomeMessage)).resolves.toBe('second');
    expect(first.send).toHaveBeenCalledTimes(3);
  });

  it('does not retry a rejected message', async () => {
    const first = fakeProvider('first', [{ ok: false, status: 422 }]);
    const client = new MailClient([first]);
    await expect(client.send(welcomeMessage)).rejects.toThrow('no provider accepted the message');
    expect(first.send).toHaveBeenCalledTimes(1);
  });

  it('refuses a message without a recipient', async () => {
    const client = new MailClient([]);
    await expect(client.send({ ...welcomeMessage, to: [] })).rejects.toThrow(
      'a message needs a recipient',
    );
  });
});
