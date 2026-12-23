import { describe, expect, it } from 'vitest';
import { getTagColor, getTagStyle } from './tagColor';

describe('tagColor', () => {
  it('returns a stable color for the same tag', () => {
    expect(getTagColor('TIME-141', 'light')).toEqual(getTagColor('TIME-141', 'light'));
  });

  it('gives different tags different colors', () => {
    const colors = new Set(
      ['TIME-141', 'TIME-207', 'NORN-4', 'ABC-1'].map((tag) => getTagColor(tag, 'light').bg)
    );
    expect(colors.size).toBeGreaterThan(1);
  });

  it('separates TIME-296 and TIME-207', () => {
    expect(getTagColor('TIME-296', 'light').bg).not.toBe(getTagColor('TIME-207', 'light').bg);
    expect(getTagColor('TIME-296', 'dark').bg).not.toBe(getTagColor('TIME-207', 'dark').bg);
  });

  it('uses theme-specific colors', () => {
    const light = getTagColor('TIME-141', 'light');
    const dark = getTagColor('TIME-141', 'dark');
    expect(light.bg).not.toBe(dark.bg);
    expect(light.text).not.toBe(dark.text);
  });

  it('builds an inline style with background, text, and ring', () => {
    const colors = getTagColor('TIME-141', 'dark');
    const style = getTagStyle('TIME-141', 'dark');
    expect(style).toContain(`background: ${colors.bg}`);
    expect(style).toContain(`color: ${colors.text}`);
    expect(style).toContain(`box-shadow: inset 0 0 0 1px ${colors.ring}`);
  });
});
