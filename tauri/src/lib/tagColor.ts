export type TagTheme = 'light' | 'dark';

export interface TagColors {
  bg: string;
  text: string;
  ring: string;
}

type Rgb = [number, number, number];

// The Apple system color palette used by freespace's file-type view, plus
// its four extra category hues. Ordered so adjacent issue numbers contrast.
const ISSUE_PALETTE: ReadonlyArray<{ name: string; base: string }> = [
  { name: 'blue', base: '#007AFF' },
  { name: 'green', base: '#30D158' },
  { name: 'purple', base: '#BF5AF2' },
  { name: 'orange', base: '#FF9F0A' },
  { name: 'teal', base: '#5AC8FA' },
  { name: 'pink', base: '#FF375F' },
  { name: 'indigo', base: '#5E5CE6' },
  { name: 'mint', base: '#00C7BE' },
  { name: 'yellow', base: '#FFD60A' },
  { name: 'red', base: '#FF6B6B' },
  { name: 'brown', base: '#AC8E68' },
  { name: 'olive', base: '#9C9A3C' },
  { name: 'crimson', base: '#C2185B' },
  { name: 'gray', base: '#8E8E93' },
];

const WHITE: Rgb = [255, 255, 255];
const BLACK: Rgb = [0, 0, 0];
const DARK_SURFACE: Rgb = [30, 30, 30];

function parseHex(hex: string): Rgb {
  const value = hex.replace('#', '');
  return [
    parseInt(value.slice(0, 2), 16),
    parseInt(value.slice(2, 4), 16),
    parseInt(value.slice(4, 6), 16),
  ];
}

function mixHex(base: Rgb, target: Rgb, baseWeight: number): string {
  const channel = (index: number) => {
    const mixed = Math.round(base[index] * baseWeight + target[index] * (1 - baseWeight));
    return mixed.toString(16).padStart(2, '0');
  };
  return `#${channel(0)}${channel(1)}${channel(2)}`;
}

const TAG_PALETTE: ReadonlyArray<Record<TagTheme, TagColors>> = ISSUE_PALETTE.map(
  ({ base }) => {
    const rgb = parseHex(base);
    return {
      light: {
        bg: mixHex(rgb, WHITE, 0.18),
        text: mixHex(rgb, BLACK, 0.48),
        ring: mixHex(rgb, WHITE, 0.4),
      },
      dark: {
        bg: mixHex(rgb, DARK_SURFACE, 0.26),
        text: mixHex(rgb, WHITE, 0.58),
        ring: mixHex(rgb, DARK_SURFACE, 0.46),
      },
    };
  }
);

function hashTag(tag: string): number {
  let hash = 5381;
  for (let i = 0; i < tag.length; i += 1) {
    hash = ((hash << 5) + hash + tag.charCodeAt(i)) | 0;
  }
  return hash;
}

export function getTagColor(tag: string, theme: TagTheme): TagColors {
  const entry = TAG_PALETTE[Math.abs(hashTag(tag)) % TAG_PALETTE.length];
  return entry[theme];
}

export function getTagStyle(tag: string, theme: TagTheme): string {
  const colors = getTagColor(tag, theme);
  return `background: ${colors.bg}; color: ${colors.text}; box-shadow: inset 0 0 0 1px ${colors.ring};`;
}
