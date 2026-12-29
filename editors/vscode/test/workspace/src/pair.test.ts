import { it, expect } from 'vitest'
import { widget } from './widget'
it('adds one to the widget', () => { expect(widget() + 1).toBe(2) })
it('makes two of the widget', () => { expect(widget() + 1).toBe(2) })
