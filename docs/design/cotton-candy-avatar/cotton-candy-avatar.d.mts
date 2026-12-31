// Types for cotton-candy-avatar.mjs.

/** Algorithm version. Any change that alters an avatar for an existing seed must bump it. */
export declare const VERSION: number;

export interface AvatarSpec {
  version: number;
  /** 32-bit unsigned seed. */
  seed: number;
  family: 'bright' | 'muted' | 'sunny';
  split: 'even' | 'main colour larger' | 'second colour larger';
  cloud: 'dark' | 'deep' | 'vivid';
  ground: 'pale' | 'tinted' | 'rich';
  lighter: boolean;
  /** Main and second hue, whole degrees. */
  hues: [number, number];
  /** Lowercase #rrggbb. */
  colors: { one: string; two: string; pale1: string; pale2: string; edge: string; ink: string; inkShadow: string };
  /** Base gradient from (x1, y1) to (x2, y2) in the 1024 square. */
  axis: [number, number, number, number];
  /** [x, y, rx, ry, rotation in degrees] for cloud one and cloud two. */
  clouds: [[number, number, number, number, number], [number, number, number, number, number]];
}

export interface AvatarSvgOptions {
  /** What to write over the disc; the host picks it, usually the first character of the name, upper-cased. */
  letter?: string;
  /** CSS font-family. Default Nunito, ui-rounded, system-ui, sans-serif. */
  font?: string;
  /** Default 300. */
  weight?: number;
  /** Font size as a share of the avatar. Default 330 / 1024. */
  scale?: number;
  /** Baseline below the centre as a share of the font size. Default 0.36. */
  drop?: number;
}

/** How a spec is drawn; the same numbers the Swift and Kotlin renderers use. */
export declare const RECIPE: {
  base: [number, number];
  cloudReach: number;
  cloud: [number, number][];
  edge: [number, number][];
  letterShadow: [number, number];
};

/** FNV-1a over bytes: the 32-byte account ID for people, the UTF-8 of any other identifier. */
export declare function seedOf(bytes: Iterable<number>): number;
export declare function seedFromText(text: string): number;
export declare function avatarSpec(seed: number): AvatarSpec;
/** The avatar as an SVG string, `size` pixels square. */
export declare function avatarSvg(spec: AvatarSpec, size: number, options?: AvatarSvgOptions): string;
export declare function lchRgb(L: number, C: number, h: number): [number, number, number];
export declare function rng(seed: number): () => number;
