export interface Message {
  to: string[];
  subject: string;
  body: string;
}

export interface Provider {
  name: string;
  send(message: Message): Promise<{ ok: boolean; status: number }>;
}

export class MailClient {
  constructor(
    private readonly providers: Provider[],
    private readonly retries = 2,
  ) {}

  async send(message: Message): Promise<string> {
    if (message.to.length === 0) {
      throw new Error('a message needs a recipient');
    }
    if (!message.subject && !message.body) {
      throw new Error('a message needs a subject or a body');
    }
    for (const provider of this.providers) {
      for (let attempt = 0; attempt <= this.retries; attempt++) {
        const result = await provider.send(message);
        if (result.ok) {
          return provider.name;
        }
        if (result.status >= 400 && result.status < 500) {
          break;
        }
      }
    }
    throw new Error('no provider accepted the message');
  }
}
