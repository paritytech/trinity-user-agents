---
title: "Cotton Candy avatar"
type: design
status: draft
author: SabitKadyr
created: 2026-12-09
pr: 2648
---

# Cotton Candy avatar

_A letter avatar generated from the account itself. Algorithm and drawing: [SPEC](cotton-candy-avatar/SPEC.md) ·
reference implementation: [cotton-candy-avatar.mjs](cotton-candy-avatar/cotton-candy-avatar.mjs) ·
expected outputs: [vectors.txt](cotton-candy-avatar/vectors.txt)._

Two soft clouds of colour sit side by side on a pale disc that glows at the edge, with a light letter. Every device
computes the avatar from the account ID with the same algorithm, so an account looks the same to everyone, on iOS,
Android and the web, with nothing stored or sent.

Today that is not the case. iOS seeds `AvatarColorPalette` from a hex string and Android seeds `AvatarColorScheme` from
raw bytes with a different hash, so the same account usually gets different colours on the two platforms.

## What is in the tree

| Where | What |
|---|---|
| `hosts/ios/Packages/CottonCandyAvatar/` | Swift package (iOS 17): `CottonCandySpec`, `CottonCandyBackground`, `.cottonCandyLetter`, `CottonCandyAvatar`; tests against the vectors |
| `hosts/android/design/…/components/avatar/cottoncandy/` | `CottonCandySpec` (pure Kotlin) and `CottonCandyPainter` (Compose `Painter`); `CottonCandySpecTest` against the vectors |
| `docs/design/cotton-candy-avatar/` | the spec, the reference ES module with types, and `vectors.txt` with `check-vectors.mjs` |

Nothing is wired into the apps yet. Sections 2 and 3 below show how to wire it in.

The three implementations give exactly the same output for all 1212 vectors. These cover the dev accounts, 200 names,
non-ASCII text and 1000 random account IDs, and were cross-checked on 4212 before landing. The SwiftUI drawing differs
from the reference SVG by 1/255 on average (4/255 at worst). The Compose painter compiles against Compose UI 1.11.1 but
has not been drawn on a device yet.

They are native ports rather than a call into the Rust core. The drawing has to be SwiftUI and Compose anyway, and the
spec is about 150 lines of arithmetic run once per avatar. A Rust port can replace both later and be checked against
the same vectors.

## 1. Seeds: one rule for both apps

The avatar is only the same everywhere if both apps feed the same bytes. Use the **32-byte account ID** for anyone
with an account, and UTF-8 text for everything else.

| Where | Today | Change |
|---|---|---|
| iOS `Chat.Id.colorSeed`, `.person` | `accountId.toHex()` | none: `CottonCandySpec.seed(colorSeed:)` reads 64 hex digits as the 32 bytes |
| iOS `Chat.Id.colorSeed`, `.chatExtension(extId, roomId:)` | `extId` | `"ChatExtension:\(extId)"`, without the room. Extension IDs are plain strings on both platforms, so this is exactly the bytes of Android's `ChatId.forExtension` |
| iOS `TransferAmountViewLayout.swift` | `recipient.address` (SS58 text) | the recipient's account ID in hex |
| iOS `SearchAccountTableViewCell.swift` | account ID hex, falls back to the address | none |
| iOS `ChatCallPresenter`, `SearchContactPresenter` | `accountId.toHex()` | none |
| Android `ChatDisplayGenerator` | `accountId.value` | none |
| Android `ChatEngine.getDefaultChatExtensionDisplay` | `chatId.value.value` | none for `ChatExtension:<id>`; if the id can be a room (`…:<room>`), seed from `ChatId.extensionPrefixBytes(extensionId)` so a bot looks the same in every room and on iOS |
| Android `BlockedUsersViewModel`, `SendPaymentUiMapper`, `SendEnterAmountViewModel` (`ExtractedAddressParcel`) | `accountId` bytes | none |
| Android `SendEnterAmountViewModel` (`CoinsViaSubmitter`) | `submitterPayload` | check what iOS uses for the same recipient; both must agree |
| Android `ChatSearchUiMapper.toFallbackAvatarModel` | the name's UTF-8 | a fallback with no account behind it; fine as long as iOS does the same |

Apps, domains and brands (`ResolvedProduct+Apps`, `ProductIconImageDataProvider`, `FundingProviderLogo`) can keep
their text identifiers, as long as both platforms use the same text.

## 2. iOS

1. Add `.package(path: "../CottonCandyAvatar")` to `Packages/PolkadotUI/Package.swift` and
   `.product(name: "CottonCandyAvatar", package: "CottonCandyAvatar")` to the `PolkadotUI` target.
2. `AvatarViewModel` keeps the spec next to the old colours:

   ```swift
   import CottonCandyAvatar

   public let cottonCandy: CottonCandySpec?   // nil for images and monograms

   public static func colored(text: String, colorSeed: String) -> AvatarViewModel {
       let palette = AvatarColorPalette.color(for: colorSeed)
       return AvatarViewModel(
           backgroundColor: UIColor(palette.background),
           image: nil,
           textColor: UIColor(palette.text),
           text: text.uppercased(),
           cottonCandy: CottonCandySpec(seed: CottonCandySpec.seed(colorSeed: colorSeed))
       )
   }
   ```

3. **A light face.** The design wants Inter Light, but the app bundles only Inter Regular, Medium and SemiBold, so a
   light weight has nothing to draw with and stays Regular. Add `Inter-Light.ttf` (same family and licence) next to the
   other Inter files and register it the same way.
4. `DSLetterAvatar` takes `cottonCandy: CottonCandySpec?`. When there is one, it draws the Cotton Candy avatar in place
   of the flat circle, with the letter in Inter Light at 0.47 of the diameter:

   ```swift
   public var body: some View {
       if let cottonCandy {
           Text(letter)
               .font(.custom("Inter-Light", size: size.dimension * 0.47))
               .lineLimit(1)
               .cottonCandyLetter(cottonCandy, size: size.dimension)
               .frame(width: size.dimension, height: size.dimension)
               .background { CottonCandyBackground(spec: cottonCandy) }
       } else {
           // the current flat letter avatar
       }
   }
   ```

   `DSAvatar` passes `viewModel.cottonCandy` on. `DSAvatarView` (UIKit), `DSAsyncAvatar` and `DSSearchAvatarView` all
   go through `DSAvatar` and need nothing more. `AvatarViewSUI` draws its own letter avatar (in `ChatRequestList` and
   `AvatarGroup`) and needs the same change. The `DSLetterAvatar` in `DSChatListItem` is preview-only.

## 3. Android

1. `AvatarUiModel.Name` carries the spec. A factory keeps the call sites short:

   ```kotlin
   data class Name(val name: String, val colorScheme: AvatarColorScheme, val cottonCandy: CottonCandySpec) : AvatarUiModel() {
       companion object {
           fun from(name: String, seed: ByteArray) = Name(name, AvatarColorScheme.from(seed), CottonCandySpec.from(seed))
       }
   }
   ```

   Every place that builds a `Name` changes, since it gains a required field:

   | Where | Change |
   |---|---|
   | `CallViewModel`, `ChatDisplayUiModel` (`toNameUi`) | `AvatarUiModel.Name.from(name, themeSeed)` |
   | `BlockedUsersViewModel`, `SendPaymentUiMapper` | `AvatarUiModel.Name.from(name, accountId.value)` |
   | `FundingProviderLogo`, `ChatSearchUiMapper.toFallbackAvatarModel` | `AvatarUiModel.Name.from(text, text.encodeToByteArray())` |
   | `EnterAmountRecipient` | builds the model from `avatarColor`, which comes through `SendEnterAmountUiState.recipientAvatarColor` from `RecipientInfo.avatarColor` in `SendEnterAmountViewModel`. Carry a `CottonCandySpec` next to it along that chain, from the same bytes as `AvatarColorScheme.from` (the account ID, or `submitterPayload`) |
   | `AvatarModelMocks.fromName`, the colour-scheme preview in `Avatar.kt`, the `PublicProfileAvatarRenderingTest` placeholder | `AvatarUiModel.Name.from(name, name.encodeToByteArray())` |

2. **A light face.** The design system's Inter is a variable font, but its `FontFamily` declares only weights 400, 500
   and 600, so `FontWeight.Light` falls back to Regular. Declare the light weight from the same file:

   ```kotlin
   private val InterLight = FontFamily(
       Font(R.font.inter_variable, FontWeight.Light, variationSettings = FontVariation.Settings(FontVariation.weight(300)))
   )
   ```

   `R` is `io.paritytech.polkadotapp.designsystem.R`. This was checked in design system 1.0.0; the app is on 1.0.4.
3. The letter painter becomes the Cotton Candy painter. It is a `Painter`, so it also stands in while an image loads or
   when it fails, as the current one does:

   ```kotlin
   @Composable
   private fun rememberLetterAvatarPainter(model: AvatarUiModel.Name): Painter {
       val typography = PolkadotTheme.typography
       val textMeasurer = rememberTextMeasurer()

       return remember(model, typography, textMeasurer) {
           CottonCandyPainter(
               spec = model.cottonCandy,
               letter = model.name.firstOrNull()?.uppercase() ?: "?",
               textStyle = { avatarTextStyle(typography, it).copy(fontFamily = InterLight) },
               textMeasurer = textMeasurer,
           )
       }
   }
   ```

   In `LetterAvatar`, give `PolkadotSurface` a transparent colour so the old background does not show at the rim.
   The painter uses gradients only, so it looks the same on API 29 as on 36.

## 4. Web

```js
import { avatarSpec, avatarSvg, seedOf } from './cotton-candy-avatar.mjs';
const svg = avatarSvg(avatarSpec(seedOf(accountIdBytes)), 64, { letter: 'A', font: 'Inter, system-ui, sans-serif', scale: 480 / 1024, drop: 0.3625 });
```

## 5. Rollout

- Turn it on in both apps in the same release, behind one flag. That also ends today's iOS/Android colour mismatch.
- `VERSION` is 1. Never change what v1 gives for a seed: everyone's avatar would change under them. A new look is v2.
  Run `node docs/design/cotton-candy-avatar/check-vectors.mjs --write` for the new expected outputs, copy `vectors.txt`
  to both test folders, and ship it on both platforms together.
- `swift test` in the package, `CottonCandySpecTest` in `:design`, and `check-vectors.mjs` keep the three in step.

## 6. Not checked yet

- The Compose painter has only been compiled. It has not been drawn on a device or emulator, and its shadow radius
  comes from Skia's formula, not a measurement.
- The SwiftUI drawing was compared on macOS with `ImageRenderer`. It builds for the iOS Simulator but has not been looked at on an iPhone.
- The light letter on a device: Inter Light has to be added on iOS, and declared on Android as section 3 shows.
- How it looks in the app's real screens, Shaderlab materials included.
