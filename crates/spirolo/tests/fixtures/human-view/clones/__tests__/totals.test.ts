import { describe, expect, it } from 'vitest';
import { canMove, discounted, isCurrency, subtotal } from '../totals';

const order = [
  { price: 12, quantity: 2 },
  { price: 5, quantity: 1 },
];

describe('totals', () => {
  it('adds price times quantity over every line', () => {
    expect(subtotal([{ price: 12, quantity: 2 }, { price: 5, quantity: 1 }])).toBe(29);
  });

  it('should total an order', () => {
    expect(subtotal(order)).toBeTruthy();
  });

  it('is zero for no lines', () => {
    expect(subtotal([])).toBe(0);
  });

  it('rejects a line with no quantity', () => {
    expect(() => subtotal([{ price: 12, quantity: 0 }])).toThrow('a line needs a positive quantity');
  });

  it('takes a percentage off', () => {
    expect(discounted(80, 25)).toBe(60);
  });

  it('rejects a discount above 100 percent', () => {
    expect(() => discounted(80, 120)).toThrow('a discount is between 0 and 100 percent');
  });

  it('accepts the currencies it settles in', () => {
    expect(isCurrency('CHF')).toBe(true);
    expect(isCurrency('GBP')).toBe(false);
  });

  it('moves a pending payment to paid', () => {
    expect(canMove('pending', 'paid')).toBe(true);
  });

  it('never moves a refund back', () => {
    expect(canMove('refunded', 'paid')).toBe(false);
  });
});
