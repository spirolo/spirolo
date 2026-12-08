import { beforeEach, describe, expect, it } from 'vitest';
import { loadTemplate } from '../../templates/loader';
import { registry } from '../../templates/registry';
import { defaultLocale } from '../../i18n/locale';
import { sampleRecipient } from '../../fixtures/recipients';
import { escapeHtml, placeholders, render, type Template } from './engine';

let template: Template;

function greeting(body: string): Template {
  return { name: 'greeting', body };
}

beforeEach(() => {
  template = greeting('Hello {{ name }}, welcome to {{ place }}.');
});

describe('render', () => {
  it('fills every placeholder from the data', () => {
    expect(render(template, { name: 'Ada', place: 'Zurich' })).toBe(
      'Hello Ada, welcome to Zurich.',
    );
  });

  it('leaves a missing value empty', () => {
    expect(render(template, { name: 'Ada' })).toBe('Hello Ada, welcome to .');
  });

  it('escapes the values it inserts', () => {
    const html = render(template, { name: '<b>Ada</b>', place: 'Zurich' });
    expect(html).toBeTruthy();
    expect(html).toContain('&lt;b&gt;Ada&lt;/b&gt;');
  });

  it('should handle an empty data object', () => {
    expect(render(template, {})).toBeDefined();
  });

  it('should handle a nested data object', () => {
    const html = render(template, { name: { first: 'Ada' }, place: 'Zurich' });
    expect(html).toBeDefined();
    expect(html).toBeTruthy();
  });
});

describe('placeholders', () => {
  it('lists the keys a template reads, in order', () => {
    expect(placeholders(template)).toEqual(['name', 'place']);
  });

  it('reads the registered templates', () => {
    const stored = registry.get(loadTemplate('welcome', defaultLocale));
    expect(placeholders(greeting(stored))).toEqual(['recipient']);
    expect(render(greeting(stored), { recipient: sampleRecipient })).not.toBeNull();
  });
});

describe('escapeHtml', () => {
  it('escapes the four characters HTML reads', () => {
    expect(escapeHtml('<a href="x">&</a>')).toBe(
      '&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;',
    );
  });
});
