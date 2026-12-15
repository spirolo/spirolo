export interface Line {
  price: number;
  quantity: number;
}

export type Status = 'pending' | 'paid' | 'refunded' | 'failed';

const CURRENCIES = ['CHF', 'EUR', 'USD'];

const TRANSITIONS: Record<Status, Status[]> = {
  pending: ['paid', 'failed'],
  paid: ['refunded'],
  refunded: [],
  failed: ['pending'],
};

export function subtotal(lines: Line[]): number {
  let total = 0;
  for (const line of lines) {
    if (line.quantity <= 0) {
      throw new Error('a line needs a positive quantity');
    }
    total += line.price * line.quantity;
  }
  return total;
}

export function discounted(amount: number, percent: number): number {
  if (percent < 0 || percent > 100) {
    throw new Error('a discount is between 0 and 100 percent');
  }
  return Math.round(amount * (100 - percent)) / 100;
}

export function isCurrency(code: string): boolean {
  return CURRENCIES.includes(code);
}

export function canMove(from: Status, to: Status): boolean {
  return TRANSITIONS[from].includes(to);
}
