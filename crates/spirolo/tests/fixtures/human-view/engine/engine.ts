export interface Template {
  name: string;
  body: string;
}

export type Data = Record<string, unknown>;

const PLACEHOLDER = /\{\{\s*(\w+)\s*\}\}/g;

export function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export function placeholders(template: Template): string[] {
  return [...template.body.matchAll(PLACEHOLDER)].map((match) => match[1]);
}

export function render(template: Template, data: Data): string {
  return template.body.replace(PLACEHOLDER, (_, key: string) => {
    const value = data[key];
    if (value === undefined || value === null) {
      return '';
    }
    return escapeHtml(String(value));
  });
}
