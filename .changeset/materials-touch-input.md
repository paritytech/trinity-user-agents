---
"@parity/truapi": major
---

Renderer trees take touch. A `Touch` node takes the finger over its children and fires its triggers as actions with an empty payload: a tap in a region, a drag from one region to another, or a trail covering a share of the node. The `Materials` nodes inside it read the finger through three new arguments the host fills, `Parameter::Touch`, `Parameter::TouchState` and `Parameter::Elapsed`, and the trail through `ImageRef::Trail`, as the Materials RFC defines.

A `Materials` node draws past its bounds by `MaterialsProps::bleed` logical pixels on every side, at most 64, over the rest of the tree. A `Touch` node keeps a replay clock with `TouchProps::replay`, which a `Parameter::Replay` argument reads: it starts at the first draw and starts again when a finger goes down once the story has played out. Text takes a medium weight with `TypographyStyle::BodyMediumMedium`.

`MaterialsProps::bleed` changes the encoding of a `Materials` node, so a product that sends one must update together with the host. A Pocket face kept before this change that holds a `Materials` node does not decode reliably, and is right again once its product renders the card. A drag or trail trigger fires once while the `Touch` node keeps its state, so a tree resent with equal props does not fire it again. A host answers `HostFeatureSupportedRequest::RendererTouch` itself, and the core answers no while materials are off. Android draws a `Touch` node as a box and answers no, and draws `BodyMediumMedium` at regular weight until it has a medium body face.
