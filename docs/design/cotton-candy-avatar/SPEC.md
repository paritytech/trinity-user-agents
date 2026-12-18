# Cotton Candy avatar, algorithm v1

The reference implementation is `avatarSpec` in [`cotton-candy-avatar.mjs`](cotton-candy-avatar.mjs). This page says
what it does so another port can follow it; when the two disagree, the code and [`vectors.txt`](vectors.txt) win.

## 1. Seed

`seed = FNV-1a-32(bytes)`: start at `2166136261`; for each byte, `h = (h XOR byte) * 16777619 mod 2^32`.

| Avatar for | Bytes |
|---|---|
| An account (person, contact, recipient) | the 32-byte account ID, never its SS58 address or hex text |
| An extension chat | UTF-8 of `ChatExtension:<extensionId>`, the same bytes Android's `ChatId.forExtension` holds |
| Anything else (an app, a brand) | UTF-8 of its stable identifier |

## 2. Random numbers

mulberry32 in unsigned 32-bit arithmetic (all `+` and `*` wrap):

```
state += 0x6D2B79F5
t = (state ^ (state >> 15)) * (1 | state)
t = (t + ((t ^ (t >> 7)) * (61 | t))) ^ t
return (t ^ (t >> 14)) / 4294967296        // a double in [0, 1)
```

Colours use the stream seeded with `seed`; geometry uses a second stream seeded with `seed ^ 0x5BD1E995`.

## 3. Choices (colour stream, in this order)

| Draw | Result |
|---|---|
| 1 | `h1 = r * 360`, the main hue |
| 2 | `dv`: `drift = (dv < 0.5 ? -1 : 1) * (22 + (dv < 0.5 ? dv : dv - 0.5) * 2 * 14)` |
| 3 | `lighter = r < 0.5` |
| 4 | split: `< 0.4` even, else subtract 0.4: `< 0.3` main, else subtract 0.3: `< 0.3` second, else second |
| 5 | cloud tone: `< 0.25` dark, `< 0.55` deep, else vivid |
| 6 | ground tone: `< 0.3` tinted, `< 0.48` rich, else pale |
| 7 | family: if `h1` is sunny, draw once and discard, family = sunny; otherwise `< 0.2` muted, else bright |

`wrap(h) = ((h % 360) + 360) % 360` with a truncating `%`. A hue is *sunny* when `55 < wrap(h) < 135`.
`second = drift`, except for bright and muted when `h1 + drift` is sunny: then `second = -drift`. `h2 = wrap(h1 + second)`.

## 4. Colours

Families give `(L, C)` per tone, and `second = (step, ceiling, floor)`:

| | dark | deep | vivid | pale | tinted | rich | second |
|---|---|---|---|---|---|---|---|
| bright | .45 .18 | .52 .20 | .61 .23 | .94 .035 | .87 .08 | .80 .11 | .06 .67 .40 |
| muted | .42 .07 | .48 .08 | .55 .09 | .93 .02 | .86 .04 | .78 .055 | .06 .62 .36 |
| sunny | .78 .16 | .83 .17 | .88 .18 | .97 .03 | .94 .06 | .90 .09 | .05 .94 .74 |

`L2 = lighter ? min(L + step, ceiling) : max(L - step, floor)`.

`col(L, C, h)` adjusts the lightness of the two cloud colours before conversion, in this order:
- bright and `20 < h < 55`: `L += (h - 20) / 35 * max(0, 0.65 - L) * 0.9`
- not sunny and `130 < h < 210`: `L -= 0.05 * sin((h - 130) / 80 * PI)`
- sunny and `|h - 100| < 30`: `L = min(0.95, L + 0.1 * cos((h - 100) * PI / 60))`

| Colour | Value |
|---|---|
| one | `col(L, C, h1)` with the cloud tone's L, C |
| two | `col(L2, C, h2)` |
| pale1, pale2 | `oklch(groundL, groundC, h1)`, `oklch(groundL, groundC, h2)` |
| edge | `oklch(0.98, 0.035, wrap(h1 + second / 2))` |
| ink | sunny: `oklch(0.31, 0.07, h1)`; otherwise white |
| inkShadow | sunny: `oklch(groundL, groundC, h1)`; otherwise white |

`oklch(L, C, h)` is OKLCH to sRGB with the coefficients in the code. Cube with `x * x * x`, not `pow`. If any linear
channel falls outside `[-0.0005, 1.0005]`, lower C by 0.005 and try again (C ≥ 0; grey `#808080` if nothing fits).
Clamp to [0, 1], apply the sRGB curve (`12.92 x` up to 0.0031308, else `1.055 x^(1/2.4) - 0.055`), then multiply by 255 and round.

## 5. Geometry (geometry stream, in this order)

1. `a = r * 2 * PI`; `ux = cos a`, `uy = sin a`
2. radii: even `330 + r*40, 330 + r*40`; main `390 + r*40, 280 + r*30`; second `280 + r*30, 390 + r*40`
3. `s1 = (r - 0.5) * 120`, then `s2` the same way
4. `ry1 = r1 * (1 + r * 0.3)`, then `ry2` the same way

`seam = (r1 - r2) * 0.35`, `c1 = seam - r1 + 110`, `c2 = seam + r2 - 110`.
Centres: `x = 512 + ux * c - uy * s`, `y = 512 + uy * c + ux * s`. Rotation: `a * 180 / PI` degrees.
Axis: `(512 - ux*512, 512 - uy*512)` to `(512 + ux*512, 512 + uy*512)`.

## 6. Rounding and floating point

- Round half up: `floor(v + 0.5)`. Every output is a whole number (RGB bytes, 1024-space units, degrees).
- IEEE-754 doubles, operations left to right as written, no fused multiply-add.
- `sin`, `cos` and `pow` from fdlibm or as accurate. V8, Java `StrictMath` (fdlibm, also on Android) and Apple's libm on macOS all reproduce the vectors exactly.

## 7. Drawing

In a 1024 square, clipped to the circle `(512, 512, r 512)`:

1. **Base:** a linear gradient along the axis, `pale1` at 0.25 and `pale2` at 0.75, padded at both ends.
2. **Clouds:** cloud one, then cloud two. Translate to `(x, y)`, rotate by `rotation`, scale `(1, ry / rx)`, then fill a circle of
   radius `rx * 5/3` with a radial gradient of the cloud colour at alpha stops
   `0:1, .3:.966, .45:.81, .6:.49, .7:.25, .8:.1, .9:.03, 1:0`.
   This is close to a Gaussian blur of the ellipse; it is used instead because Android before API 31 cannot blur.
3. **Edge glow:** the whole disc, a radial gradient of `edge` from the centre to 512, alpha stops `.5:0, .74:.16, .9:.42, 1:.72`.
4. **Letter:** the host's font, light weight, centred, colour `ink`. Behind it is a copy in `inkShadow` at opacity 0.55,
   blurred with a standard deviation of `16 / 1024` of the diameter. Android's shadow radius is `(sigma - 0.5) / 0.57735`.

All gradients interpolate in sRGB.

## 8. Versions

`VERSION = 1`. A change that alters any avatar for an existing seed changes how people look to each other, so it gets a
new version and new vectors, and ships on every platform in the same release.
