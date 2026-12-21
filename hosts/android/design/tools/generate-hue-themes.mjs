// Builds the hue themes table: every whole-degree hue, by day and by night, through the color generator of
// paritytech/polkadot-app-design-system (feat/generated-color-system: color/seeds.json + roles.json, lib/color/generate.js).
//
//   node design/tools/generate-hue-themes.mjs <generator checkout>
//
// A hue theme is one seed, its primary: the hue, with the chroma interpolated between the designed hue themes'
// seeds (Tokyo, Lisbon, Malta), so a hue on a seed gets that theme's chroma. This is the onboarding prototype's
// chromaAt; it belongs in seeds.json as a rule, and until then it lives here, as in the iOS host's generator.
//
// The designed hue themes (Tokyo, Lisbon, Malta) are rows of the same table, generated from their own seeds by day,
// so the theme line runs through them without a seam.
//
// Writes, from the design module:
//   src/main/resources/io/paritytech/polkadotapp/design/theme/hue/hue-themes.bin
//       day 0…359, night 0…359, then the designed hue themes; one Int32 ARGB little-endian per token, in TOKENS order
//   src/main/java/io/paritytech/polkadotapp/design/theme/hue/HueThemePalette.kt

import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const generatorRoot = process.argv[2];
if (!generatorRoot) {
  console.error('usage: node design/tools/generate-hue-themes.mjs <polkadot-app-design-system checkout>');
  process.exit(1);
}
const moduleRoot = join(dirname(fileURLToPath(import.meta.url)), '..');
const { loadConfig, generatePalette } = await import(pathToFileURL(join(generatorRoot, 'lib/color/generate.js')).href);
const config = loadConfig(generatorRoot);

// PolkadotColorsPalette's groups and leaves; a leaf's role is its path in kebab case.
const PALETTE = {
  avatar: {
    bg: ['amethyst', 'emerald', 'garnet', 'onyx', 'opal', 'pearl', 'ruby', 'sapphire', 'topaz', 'turquoise'],
    fg: ['amethyst', 'emerald', 'garnet', 'onyx', 'opal', 'pearl', 'ruby', 'sapphire', 'topaz', 'turquoise'],
  },
  bg: {
    accent: null,
    action: [
      'active', 'disabled', 'error', 'primary', 'primaryHover', 'primaryInverted', 'primaryInvertedHover', 'secondary',
      'secondaryHover', 'secondaryInverted', 'secondaryInvertedHover', 'tertiary', 'tertiaryHover', 'tertiaryInverted',
      'tertiaryInvertedHover',
    ],
    illustration: ['dark', 'darkMuted', 'light', 'lightMuted'],
    selection: ['containerActive', 'containerActiveInverted', 'containerHover', 'containerHoverInverted'],
    status: ['error', 'errorHover', 'success', 'successHover', 'warning', 'warningHover'],
    surface: ['container', 'containerInverted', 'main', 'nested', 'nestedInverted', 'overlay'],
  },
  fg: [
    'disabled', 'error', 'link', 'linkHover', 'primary', 'primaryInverted', 'secondary', 'secondaryHover',
    'secondaryInverted', 'secondaryInvertedHover', 'staticWhite', 'success', 'tertiary', 'tertiaryInverted', 'warning',
  ],
  focus: ['error', 'ring'],
  gradient: ['navigationOverlayEnd', 'navigationOverlayStart'],
  shadow: ['medium', 'soft'],
  stroke: ['cutout', 'error', 'primary', 'primaryInverted', 'secondary', 'success', 'tertiary', 'warning'],
};

const kebab = (name) => name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);
const pascal = (name) => name[0].toUpperCase() + name.slice(1);

const tokens = [];
const collect = (node, path) => {
  if (node === null) {
    tokens.push(path);
  } else if (Array.isArray(node)) {
    node.forEach((leaf) => tokens.push([...path, leaf]));
  } else {
    Object.entries(node).forEach(([key, child]) => collect(child, [...path, key]));
  }
};
collect(PALETTE, []);
const roleOf = (path) => path.map(kebab).join('.');

const anchors = ['tokyo', 'lisbon', 'malta']
  .map((id) => config.seeds.themes[id].primary.components)
  .map(([, C, H]) => [H, C])
  .sort((a, b) => a[0] - b[0]);

const chromaAt = (H) => {
  for (let k = 0; k < anchors.length; k++) {
    const a = anchors[k];
    const b = anchors[(k + 1) % anchors.length];
    const span = (b[0] - a[0] + 360) % 360;
    const off = (H - a[0] + 360) % 360;
    if (off <= span) return a[1] + (b[1] - a[1]) * (off / span);
  }
  return anchors[0][1];
};

const argb = (hex) => {
  const h = hex.replace('#', '');
  const alpha = h.length === 8 ? h.slice(6, 8) : 'ff';
  return parseInt(alpha + h.slice(0, 6), 16) | 0;
};

const row = (theme, mode) => {
  const palette = generatePalette(config, { theme, mode, contrast: 'standard', accent: 'blue' });
  return tokens.map((path) => {
    const token = palette.tokens[roleOf(path)];
    if (!token) throw new Error(`The generator has no role for ${roleOf(path)}`);
    return argb(token.hex);
  });
};

const rows = [];
for (const mode of ['light', 'dark'])
  for (let H = 0; H < 360; H++) {
    const id = `hue${H}`;
    config.seeds.themes[id] = {
      name: id,
      primary: { colorSpace: 'oklch', components: [0.6, chromaAt(H), H], alpha: 1, hex: '#000000' },
      defaultAccent: 'blue',
    };
    rows.push(row(id, mode));
    delete config.seeds.themes[id];
  }

const designed = ['tokyo', 'lisbon', 'malta'];
for (const id of designed) rows.push(row(id, 'light'));

const buffer = Buffer.alloc(rows.length * tokens.length * 4);
rows.flat().forEach((v, i) => buffer.writeInt32LE(v, i * 4));
const resourceDir = 'src/main/resources/io/paritytech/polkadotapp/design/theme/hue';
writeFileSync(join(moduleRoot, resourceDir, 'hue-themes.bin'), buffer);

const indexOf = new Map(tokens.map((path, i) => [path.join('.'), i]));
const construct = (node, path, indent) => {
  const entries = Array.isArray(node) ? node.map((leaf) => [leaf, null]) : Object.entries(node);
  const lines = entries.map(([key, child]) => {
    const here = [...path, key];
    if (child === null) return `${indent}${key} = Color(row[${indexOf.get(here.join('.'))}]),`;
    const type = here.map(pascal).join('.');
    return [`${indent}${key} = ${type}(`, ...construct(child, here, indent + '    '), `${indent}),`].join('\n');
  });
  return lines;
};

const overrides = Object.entries(PALETTE).map(([group, node]) => {
  const type = pascal(group);
  return [`    override val ${group} = ${type}(`, ...construct(node, [group], '        '), '    )'].join('\n');
});

const kotlin = [
  '// Generated by design/tools/generate-hue-themes.mjs. Do not edit.',
  '',
  'package io.paritytech.polkadotapp.design.theme.hue',
  '',
  'import androidx.compose.ui.graphics.Color',
  'import io.paritytech.polkadotapp.designsystem.colors.PolkadotColorsPalette',
  '',
  'internal const val HUE_THEME_TOKEN_COUNT = ' + tokens.length,
  '',
  `internal val DESIGNED_HUE_THEME_IDS = listOf(${designed.map((id) => `"${id}"`).join(', ')})`,
  '',
  'internal class HueThemePalette(row: IntArray) : PolkadotColorsPalette() {',
  overrides.join('\n\n'),
  '}',
  '',
].join('\n');
writeFileSync(join(moduleRoot, 'src/main/java/io/paritytech/polkadotapp/design/theme/hue/HueThemePalette.kt'), kotlin);

console.log(`${rows.length} hue themes × ${tokens.length} tokens, ${buffer.length} bytes`);
