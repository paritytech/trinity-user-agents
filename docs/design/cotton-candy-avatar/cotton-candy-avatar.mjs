// Cotton Candy avatar: the reference implementation. The Swift and Kotlin ports follow it and are checked against
// vectors.txt, which it produces; a change to what it gives for any seed needs a new VERSION.
// Cotton Candy avatar, algorithm v1.
const VERSION = 1;
// rounding, the same on every platform: half up
const round = v => Math.floor(v + 0.5);
const escXml = t => t.replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
// OKLCH -> sRGB 0-255 per channel; chroma is lowered in steps of 0.005 until the colour fits
function lchRgb(L, C, h) {
  const ang = h * Math.PI / 180, cos = Math.cos(ang), sin = Math.sin(ang);
  for (let c = C; c >= 0; c -= 0.005) {
    const a = c * cos, b = c * sin;
    const l_ = L + 0.3963377774 * a + 0.2158037573 * b, m_ = L - 0.1055613458 * a - 0.0638541728 * b, s_ = L - 0.0894841775 * a - 1.291485548 * b;
    const l = l_ * l_ * l_, m = m_ * m_ * m_, s = s_ * s_ * s_;
    const rgb = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
    if (rgb.every(v => v >= -0.0005 && v <= 1.0005)) return rgb.map(v => { v = Math.min(1, Math.max(0, v)); return round((v <= 0.0031308 ? 12.92 * v : 1.055 * Math.pow(v, 1 / 2.4) - 0.055) * 255); });
  }
  return [128, 128, 128];
}
const toHex = rgb => '#' + rgb.map(v => v.toString(16).padStart(2, '0')).join('');
// the seed: FNV-1a over bytes, a 32-byte account ID or the UTF-8 of any other identifier
function seedOf(bytes) { let h = 2166136261; for (const b of bytes) { h ^= b; h = Math.imul(h, 16777619); } return h >>> 0; }
const seedFromText = text => seedOf(new TextEncoder().encode(text));
// mulberry32: numbers in [0, 1) from a 32-bit seed
const rng = seed => () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const wrap = h => ((h % 360) + 360) % 360;

// How the disc is shared between the two colours: equally, or with one of them taking more of it.
const SPLITS = [['even', 0.4], ['main colour larger', 0.3], ['second colour larger', 0.3]];
// Three families over the whole hue circle. Bright and muted carry a white letter; sunny (amber, yellow, lime)
// is too light for one, so its clouds stay light and its letter is a deep shade of the main colour.
// second: how far the second cloud's lightness steps from the first, and the ceiling and floor it keeps to.
const FAMILIES = {
  bright: { cloud: { dark: [0.45, 0.18], deep: [0.52, 0.2], vivid: [0.61, 0.23] }, ground: { pale: [0.94, 0.035], tinted: [0.87, 0.08], rich: [0.8, 0.11] }, second: [0.06, 0.67, 0.4] },
  muted: { cloud: { dark: [0.42, 0.07], deep: [0.48, 0.08], vivid: [0.55, 0.09] }, ground: { pale: [0.93, 0.02], tinted: [0.86, 0.04], rich: [0.78, 0.055] }, second: [0.06, 0.62, 0.36] },
  sunny: { cloud: { dark: [0.78, 0.16], deep: [0.83, 0.17], vivid: [0.88, 0.18] }, ground: { pale: [0.97, 0.03], tinted: [0.94, 0.06], rich: [0.9, 0.09] }, second: [0.05, 0.94, 0.74] },
};

/** Everything an avatar is drawn from, for a 32-bit seed: colours as hex, geometry in whole units of a 1024 square. */
function avatarSpec(seed) {
  const r = rng(seed), sunnyHue = h => (h = wrap(h)) > 55 && h < 135;
  const h1 = r() * 360;
  // the second colour: 22-36° one way or the other, so it reads as a second colour but a near one
  const dv = r(), drift = (dv < 0.5 ? -1 : 1) * (22 + (dv < 0.5 ? dv : dv - 0.5) * 2 * 14);
  const lighter = r() < 0.5;
  let k = r(), split = SPLITS[SPLITS.length - 1][0];
  for (const [name, w] of SPLITS) { if (k < w) { split = name; break; } k -= w; }
  // three cloud tones and three base tones
  const cv = r(), cloud = cv < 0.25 ? 'dark' : cv < 0.55 ? 'deep' : 'vivid';
  const bv = r(), ground = bv < 0.3 ? 'tinted' : bv < 0.48 ? 'rich' : 'pale';
  // muted amber, yellow and lime come out olive, so that band is always sunny
  const family = sunnyHue(h1) ? (r(), 'sunny') : r() < 0.2 ? 'muted' : 'bright', F = FAMILIES[family];
  // bright and muted second colours turn back rather than run into amber-yellow-lime, where they go ochre and olive;
  // sunny ones may leave the band, since their light shades are clean everywhere
  const second = family !== 'sunny' && sunnyHue(h1 + drift) ? -drift : drift, h2 = wrap(h1 + second);
  const col = (L, C, h) => {
    // bright oranges (20-55) lose their dark shades to brown: the warmer, the more a dark shade is lifted
    if (family === 'bright' && h > 20 && h < 55) L += (h - 20) / 35 * Math.max(0, 0.65 - L) * 0.9;
    // greens and teals (130-210) go a little darker, since a white letter reads worse on them at the same lightness
    if (family !== 'sunny' && h > 130 && h < 210) L -= 0.05 * Math.sin((h - 130) / 80 * Math.PI);
    // yellows (70-130) turn mustard below about 0.85: lift them
    if (family === 'sunny' && Math.abs(h - 100) < 30) L = Math.min(0.95, L + 0.1 * Math.cos((h - 100) * Math.PI / 60));
    return lchRgb(L, C, h);
  };
  const [hotL, hotC] = F.cloud[cloud], [paleL, paleC] = F.ground[ground], [step, ceil, floor] = F.second;
  // the second cloud is a step lighter or deeper, so the two differ in hue first and only a little in lightness
  const L2 = lighter ? Math.min(hotL + step, ceil) : Math.max(hotL - step, floor);
  const white = [255, 255, 255];
  // where the clouds sit: side by side along an axis that turns with the seed, meeting under the letter
  const q = rng(seed ^ 0x5bd1e995), a = q() * 2 * Math.PI, ux = Math.cos(a), uy = Math.sin(a);
  const [r1, r2] = split === 'even' ? [330 + q() * 40, 330 + q() * 40] : split === 'main colour larger' ? [390 + q() * 40, 280 + q() * 30] : [280 + q() * 30, 390 + q() * 40];
  // the seam moves a little toward the smaller cloud; each cloud reaches 110 past it, so the two blend there
  // rather than lie one on top of the other, and the letter on the seam stays on colour
  const seam = (r1 - r2) * 0.35, c1 = seam - r1 + 110, c2 = seam + r2 - 110;
  // each cloud also slides a little across the axis, so pairs do not always sit square to each other
  const s1 = (q() - 0.5) * 120, s2 = (q() - 0.5) * 120;
  const rot = round(a * 180 / Math.PI);
  const x1 = 512 + ux * c1 - uy * s1, y1 = 512 + uy * c1 + ux * s1, x2 = 512 + ux * c2 - uy * s2, y2 = 512 + uy * c2 + ux * s2;
  const one = [round(x1), round(y1), round(r1), round(r1 * (1 + q() * 0.3)), rot];
  const two = [round(x2), round(y2), round(r2), round(r2 * (1 + q() * 0.3)), rot];
  return {
    version: VERSION, seed, family, split, cloud, ground, lighter, hues: [round(h1), round(h2)],
    colors: {
      one: toHex(col(hotL, hotC, h1)), two: toHex(col(L2, hotC, h2)),
      // the base under both clouds runs from the pale of the main colour to the pale of the second
      pale1: toHex(lchRgb(paleL, paleC, h1)), pale2: toHex(lchRgb(paleL, paleC, h2)),
      // the edge glow: near white, tinted with the hue halfway between the two
      edge: toHex(lchRgb(0.98, 0.035, wrap(h1 + second / 2))),
      // the letter: white, or on sunny colours a deep shade of the main colour with a pale shadow behind it
      ink: toHex(family === 'sunny' ? lchRgb(0.31, 0.07, h1) : white), inkShadow: toHex(family === 'sunny' ? lchRgb(paleL, paleC, h1) : white),
    },
    // the base gradient runs from (x1, y1) to (x2, y2); clouds are [x, y, rx, ry, rotation in degrees]
    axis: [round(512 - ux * 512), round(512 - uy * 512), round(512 + ux * 512), round(512 + uy * 512)],
    clouds: [one, two],
  };
}

// How a spec is drawn, the same on every platform; everything in a 1024 square, clipped to the circle.
const RECIPE = {
  // a linear gradient along the axis: pale1 at 0.25, pale2 at 0.75
  base: [0.25, 0.75],
  // each cloud is an elliptical radial gradient of its colour reaching 5/3 of its radii, its alpha falling off like
  // a Gaussian blur and half at the radius itself; cloud one first, cloud two over it
  cloudReach: 5 / 3,
  cloud: [[0, 1], [0.3, 0.966], [0.45, 0.81], [0.6, 0.49], [0.7, 0.25], [0.8, 0.1], [0.9, 0.03], [1, 0]],
  // the edge glow: a radial gradient of the edge colour over the whole disc
  edge: [[0.5, 0], [0.74, 0.16], [0.9, 0.42], [1, 0.72]],
  // behind the letter, a copy in inkShadow at this opacity, blurred with this standard deviation
  letterShadow: [0.55, 16],
};

let serial = 0;
/** The avatar as SVG. letter: what to write (the host picks it); font, weight, scale (font size / avatar) and drop (baseline below centre / font size) set it. */
function avatarSvg(spec, size, { letter = '', font = 'Nunito, ui-rounded, system-ui, sans-serif', weight = 300, scale = 330 / 1024, drop = 0.36 } = {}) {
  const id = 'cc' + (serial++).toString(36), U = 'gradientUnits="userSpaceOnUse"', c = spec.colors, R = RECIPE, [ax1, ay1, ax2, ay2] = spec.axis;
  const fs = scale * 1024, y = 512 + drop * fs;
  const stops = (colour, list) => list.map(([o, a]) => `<stop offset="${o}" stop-color="${colour}" stop-opacity="${a}"/>`).join('');
  const ell = ([x, y, rx, ry, rot], k) => `<ellipse cx="${x}" cy="${y}" rx="${+(rx * R.cloudReach).toFixed(2)}" ry="${+(ry * R.cloudReach).toFixed(2)}" fill="url(#${id}k${k})" transform="rotate(${rot} ${x} ${y})"/>`;
  const text = (fill, extra) => `<text x="512" y="${y}" text-anchor="middle" font-family="${font}" font-weight="${weight}" font-size="${fs}" fill="${fill}"${extra}>${escXml(letter)}</text>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="${size}" height="${size}" aria-hidden="true"><defs>
<clipPath id="${id}c"><circle cx="512" cy="512" r="512"/></clipPath>
<linearGradient id="${id}g" ${U} x1="${ax1}" y1="${ay1}" x2="${ax2}" y2="${ay2}"><stop offset="${R.base[0]}" stop-color="${c.pale1}"/><stop offset="${R.base[1]}" stop-color="${c.pale2}"/></linearGradient>
<radialGradient id="${id}k0">${stops(c.one, R.cloud)}</radialGradient><radialGradient id="${id}k1">${stops(c.two, R.cloud)}</radialGradient>
<radialGradient id="${id}e" ${U} cx="512" cy="512" r="512">${stops(c.edge, R.edge)}</radialGradient>
<filter id="${id}t" filterUnits="userSpaceOnUse" x="-300" y="-300" width="1624" height="1624"><feGaussianBlur stdDeviation="${R.letterShadow[1]}"/></filter>
</defs><g clip-path="url(#${id}c)">
<rect width="1024" height="1024" fill="url(#${id}g)"/>${ell(spec.clouds[0], 0)}${ell(spec.clouds[1], 1)}
<circle cx="512" cy="512" r="512" fill="url(#${id}e)"/>
</g>${letter ? text(c.inkShadow, ` filter="url(#${id}t)" opacity="${R.letterShadow[0]}"`) + text(c.ink, '') : ''}</svg>`;
}

export { VERSION, RECIPE, avatarSpec, avatarSvg, seedOf, seedFromText, lchRgb, rng };
