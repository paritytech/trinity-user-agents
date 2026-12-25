---
title: "Renderer motion"
owner: "@ERussel"
status: draft
---

# RFC — Renderer motion

## Summary

A product-drawn body declares how it moves, once, inside its tree: values the host keeps on the device, which the
product starts in its tree and moves by command, the inputs that move them (a tap, a drag, a scratch that erases a node
to reveal what is under it), and drives that compute node properties and material arguments from a value, the device's
tilt or a clock every frame. A transition animates a node in, out or between trees. The core decides every outcome a
product can observe, the host draws every frame, and the product receives discrete events on the
[Unified Renderer](unified-renderer.md)'s action stream.

## Motivation

Products have several kinds of motion use cases: a state change that animates, a gesture such as a tap or a pan that
moves part of the card, a material whose look follows the device's tilt and time, and content hidden under a cover that
a tap or a scratch reveals.

A product cannot drive any of them itself, because a rendering frame cannot wait for the product. A worker reaches the
core asynchronously, either across a process or thread boundary, so a tree redrawn per finger move lags the finger, and
every round trip a gesture needs adds latency the person feels. Building each effect into the host instead gives every
host every effect, each with its own rules both platforms must match exactly, and the protocol grows with every new
effect.

The use cases however share one shape: something on the device changes every frame (a finger, the tilt, a clock), a node
property follows it, and the product needs only the outcome.

## Detailed Design

### Requirements

- **Local:** the frame path, from input to drawn frame, never waits on the product.
- **Product-owned:** the product owns every state an input changes, and the host keeps only what is in flight.
- **Generic:** the host draws motion without knowing what it means, such as a card, a side or a prize.
- **Consistent:** the same input reaches the same outcome on every host, because one implementation decides it.

### Model

A body's motion is declared with three modifiers appended to `v01::Modifier`, so every existing variant keeps its wire
index. Fractional numbers are thousandths, as lengths are.

```rust
/// Layout, styling and motion applied to one node.
pub enum Modifier {
    /// A number the host keeps on the device, and the inputs on this node that move it.
    Value(Value),
    /// A property of this node, computed every frame from a source.
    Drive(Drive),
    /// How this node enters, leaves, and changes between trees.
    Transition(Transition),
}
```

A value is a number the host keeps for one body. The tree says where it starts, an input or a `SetValue` moves it, and
the host animates it between rests. Inputs and `SetValue` work in whole steps, and so does what the product hears, but
the tree never carries the value's current position, so a tree may arrive at any time without disturbing it. A drive
maps a source, which is a value, the tilt or a clock, through keyframes onto one property of a node or one argument of a
material. The host evaluates drives every frame and never reports them. Only discrete outcomes reach the product: a
value came to rest, or a gesture began or was cancelled.

### Values

```rust
/// A number the host keeps on the device.
pub struct Value {
    /// Unique among the tree's values. Drives, `SetValue` and the host's state refer to it.
    pub id: String,
    /// The step the value starts on when its id first appears on a stream. Later trees do not move it.
    pub initial: i32,
    /// The lowest step the value may reach. Absent is unbounded.
    pub min: Option<i32>,
    /// The highest step the value may reach. Absent is unbounded.
    pub max: Option<i32>,
    /// How the host moves the value to a rest an input or an accessibility action chose. Absent jumps.
    pub animation: Option<Animation>,
    /// What on this node moves the value. At most one of each kind.
    pub inputs: Vec<Input>,
    /// Action the host reports `MotionEvent`s on. Absent reports nothing.
    pub action: Option<String>,
    /// Name of the adjustable accessibility action that moves the value one step up or down. Absent offers none.
    pub label: Option<String>,
    /// What the host plays as an input moves the value. Absent plays nothing.
    pub haptics: Option<Haptics>,
}

/// Haptics an input's motion plays.
pub struct Haptics {
    /// Played when the drawn value crosses a whole step under a finger.
    pub step: Option<Haptic>,
    /// Played when the core chooses the rest an input brought the value to.
    pub rest: Option<Haptic>,
}

/// A haptic from the host's own set.
pub enum Haptic {
    /// A selection tick.
    Tick,
    /// A light impact.
    Light,
    /// A medium impact.
    Medium,
    /// A heavy impact.
    Heavy,
    /// A success notification.
    Success,
}

/// Something a person does on a node that moves its value.
pub enum Input {
    /// A tap moves the value one step.
    Tap,
    /// A finger moving over the node moves the value, by how far it travels or by how much of the node it paints.
    Pan(Pan),
}

/// A finger moving over the node.
pub struct Pan {
    /// Axis the pan follows. Absent follows the finger anywhere.
    pub axis: Option<Axis>,
    /// What moves the value.
    pub moves: Moves,
    /// Steps one pan may move from where it began. Absent is unbounded.
    pub max_steps_per_gesture: Option<u32>,
    /// When the pan takes the finger from the surface around the node. Absent is `Across`.
    pub claim: Option<Claim>,
}

/// When a pan takes the finger from the surface around the node.
pub enum Claim {
    /// Every finger that lands on the node. Nothing scrolls over it.
    Any,
    /// A finger whose first movement is across the axis the surface owns; the pan keeps that finger until it lifts.
    /// Movement along the axis scrolls instead.
    Across,
}

/// How a pan moves the value.
pub enum Moves {
    /// One step per `distance` of travel along the pan's axis.
    Travel {
        /// How far the finger travels for one step, in thousandths of `unit`. Negative turns a leftward or upward
        /// travel into a positive step.
        distance: i32,
        /// What `distance` is measured in.
        unit: Length,
        /// Per mille of the way to the next step a release must have covered to rest there. Absent is 500.
        commit_at: Option<u16>,
        /// When a step completes. Absent is `OnRelease`.
        settle: Option<Settle>,
    },
    /// One step per `per_step` per mille of the node painted with `brush`. The stroke is kept for the node to draw and
    /// a material to read.
    Paint {
        /// The tip the finger paints with.
        brush: Brush,
        /// Per mille of the node painted for one step. Absent never completes a step: the value reads the covered
        /// share as a fraction of one step.
        per_step: Option<u16>,
    },
}

/// When a travel step completes.
pub enum Settle {
    /// On release, on the step nearer where the pan began or on the next one past `commit_at`.
    OnRelease,
    /// The moment the value reaches a step, as a paint step does; the finger moves nothing more until it lifts.
    OnReach,
}

/// The tip a finger paints with.
pub enum Brush {
    /// A round tip.
    Round {
        /// Radius, in logical pixels.
        radius: Size,
    },
}

/// An axis in the plane of the screen.
pub enum Axis {
    /// Sideways.
    Horizontal,
    /// Up and down.
    Vertical,
}

/// What a length along an axis is measured in.
pub enum Length {
    /// Logical pixels.
    Points,
    /// This node's size along the axis.
    Node,
    /// The room the parent leaves this node along the axis: the parent's size minus this node's.
    ParentRoom,
}

/// How the host moves a value to a new rest.
pub enum Animation {
    /// A spring that settles within `duration_ms`.
    Spring {
        /// Time to settle, in milliseconds.
        duration_ms: u32,
        /// Overshoot, in per mille. 0 does not overshoot.
        bounce_per_mille: u16,
    },
    /// A move over `duration_ms` along a curve.
    Timed {
        /// Duration, in milliseconds.
        duration_ms: u32,
        /// How the move progresses over the duration, as a keyframe curve does over its stretch. `Linear` keeps a
        /// constant speed for drives whose keyframes shape the motion, a `CubicBezier` eases, and `Step` jumps at the
        /// end.
        curve: KeyframeCurve,
    },
}
```

The product moves a value, and asks for a painted stroke, with items on the `render` stream beside the trees:

```rust
pub enum RendererNode {
    /// Moves a value the host keeps. Sent on `render` beside trees; inside a tree it draws nothing.
    SetValue {
        /// The `Value::id` to move.
        id: String,
        /// The step to move to.
        value: i32,
        /// How the host moves the value to `value`. Absent jumps.
        animation: Option<Animation>,
    },
    /// Asks for the stroke painted on the value with this id, answered once with `MotionEvent::Mask` on the value's
    /// action. Sent on `render` beside trees; inside a tree it draws nothing.
    SnapshotMask {
        /// The `Value::id` whose stroke to send.
        id: String,
    },
}
```

A value without inputs is a plain animated number: the product moves it with `SetValue` and the host animates to it.
That covers a state change, and a custom keyframed animation is a value the product steps once while drives shape the
motion. A tap moves the value one step forward, and the accessibility action named by `label` offers a step up and a
step down (for example, imagine a slider). A pan moves it continuously, one step per `distance` of travel or per
`per_step` of the node painted, within `max_steps_per_gesture` of where it began. Travel is reversible, so by default
its steps complete on release: the value rests on the step nearer where the pan began, or on the next one once it has
covered `commit_at` of the way to it. A travel that settles `OnReach` completes a step the moment the value reaches it,
and the finger moves nothing more until it lifts; a release before the step still rests by `commit_at`. A painted stroke
stays painted, so a paint step completes the moment the share reaches it, finger down or not, and a release before that
rests on the step it has passed. A value moves within `min` and `max`: travel holds at a bound while the finger goes on
and a release rests inside them, a paint step past a bound does not occur, and a tap or an accessibility action at a
bound moves nothing and reports nothing. A value carries at most one `Tap` and one `Pan`.

A value's `haptics` play on its inputs. `step` plays only under a finger, never while an animation moves the value, so a
spring that overshoots its rest does not tick. For a paint pan a step is every `per_step` of the node painted, as for a
travel pan it is every `distance` of travel. `rest` plays when the core picks the rest, at the release, at the step a
travel or a paint reaches or at the tap, not when the animation reaches it, and `SetValue` plays nothing. A host with no
haptics, or where the person turned them off, plays none, and reduced motion does not change them.

A value lives as long as its id is in the tree on one render stream:

- `initial` applies once, without animating and clamped to the bounds, when a tree first carries the id on a stream. A
  tree that repeats the id leaves the value where the host has it, whatever its `initial`. A tree that leaves the id out
  discards the value, and a tree that brings it back starts it again.
- `SetValue` moves the value to its step with its `animation`, from where the host draws it, interrupting a move in
  progress. The step is clamped to the bounds, as an input's is. One that arrives while a finger holds the value waits
  until the finger's rest. One that names no value in the current tree is dropped.
- A `SetValue` to the step the value rests on moves nothing and reports nothing.
- An input during a move takes the value from where the host draws it: a finger catches a value on its way to a rest,
  and a tap counts one step from the rest the value was heading to. The abandoned rest reports nothing.
- `SnapshotMask` answers with the stroke as the host has it when it processes the item, so a stroke still under a finger
  is not in it. It is dropped when its id names no value with a paint pan, or when the value declares no action.
- `SetValue` and `SnapshotMask` travel on the same stream as trees, so neither overtakes the tree that declares its id.

### Painting

A pan that paints erases the node along the finger's path and reveals what the tree draws under it. The host maps each
finger sample through the node's drawn transform into the node's layout frame, so the stroke stays fixed to the node
however drives move it, and paints the brush along the path between consecutive samples of one touch into two records:

- A mask texture at the host's drawing resolution, a round tip of the brush's radius with round joins. It erases the
  node and fills `ImageRef::Mask`, and it is what the person sees.
- The core's grid of cells over the node, 128 along the longer side and `max(1, round(128 × short / long))` along the
  other. A cell is marked covered when its centre lies within the brush's radius of the path. The grid alone decides the
  share, the covered cells over all cells, so every host counts the same.

The value follows the share, so a drive from the value can fade a hint or brighten the prize as the cover clears. How
the rest of the node disappears is the product's drive, such as its `Opacity` from 1 at one step to 0 at the next. Both
records hold while the value moves and reset together when it comes to rest on a step other than the one it rested on
when the stroke began, so painting starts over at each step, the product hears only the step, and the strokes are
forgotten when the body's render stream closes.

A material can style the painting, such as foil that flakes along the stroke. The [Materials](materials.md) `ImageRef`
enum gains one variant:

```rust
pub enum ImageRef {
    // Source and Noise, as in Materials.
    /// The mask texture the pan of the value with this id painted, one channel: 1 painted, 0 not, sampled linearly
    /// with clamped edges. Fills only `samplerFloat`.
    Mask(String),
}
```

The content under a painted node is in the tree, so the host has it before it is revealed. A pad the person draws on is
a paint pan with `claim: Any` and no `per_step` over ink-coloured content: the host keeps the stroke for the stream, and
the product fetches it with `SnapshotMask` when it wants it, on a Done button or on each `Lifted`, and shows it again
later as an `Image` with an inline source.

### Drives

```rust
/// A node property computed every frame from a source, through keyframes.
pub struct Drive {
    /// What the keyframes read.
    pub source: Source,
    /// The node property the keyframes set.
    pub property: DrivenProperty,
    /// Ascending in `at`.
    pub keyframes: Vec<Keyframe>,
}

/// What a drive reads.
pub enum Source {
    /// A value in the same tree, read modulo `period`.
    Value {
        /// The `Value::id`.
        id: String,
        /// Steps in one cycle of the reading. Absent reads the count as it is.
        period: Option<u32>,
    },
    /// The device's tilt about one axis, as a material's `sl_tilt` reads it. `Horizontal` is the tilt left and right,
    /// gamma over 90, from -1 to 1. `Vertical` is the tilt forward and back, beta over 90, from -2 to 2 and not
    /// clipped. Both along the device's own axes.
    Tilt(Axis),
    /// Seconds the host has drawn the node for, modulo the period. The clock pauses while the node is not drawn.
    Time {
        /// The period, in milliseconds.
        period_ms: u32,
    },
    /// 1 while a touch belongs to the node that carries the drive and 0 otherwise, moving between them with
    /// `animation`.
    Pressed {
        /// How the reading moves between 0 and 1. Absent jumps.
        animation: Option<Animation>,
    },
}

/// A node property a drive can set.
pub enum DrivenProperty {
    /// Rotation about the horizontal axis, in degrees.
    RotationX,
    /// Rotation about the vertical axis, in degrees.
    RotationY,
    /// Rotation in the plane, in degrees.
    RotationZ,
    /// Scale factor about the node's center, along one axis or both.
    Scale {
        /// The axis to scale along. Absent scales both.
        axis: Option<Axis>,
    },
    /// 0 to 1, multiplied with `Modifier::Opacity`.
    Opacity,
    /// An offset along one axis, towards the end or the bottom. In `ParentRoom`, 0 is the start and 1 the far end.
    Translation {
        /// The axis it moves along.
        axis: Axis,
        /// What one unit of the keyframes' values is.
        unit: Length,
    },
}

/// The target at one source reading.
pub struct Keyframe {
    /// The source reading, in thousandths: of a step, of the tilt, of a second, or of the press.
    pub at: i32,
    /// The target at `at`, in thousandths of the property's unit.
    pub value: i32,
    /// How the target leaves `value` for the next keyframe's.
    pub curve: KeyframeCurve,
}

/// The path from a keyframe to the next, as a timing function in CSS `@keyframes`.
pub enum KeyframeCurve {
    /// A straight line to the next keyframe.
    Linear,
    /// Holds this keyframe's value until the next, then jumps.
    Step,
    /// A CSS `cubic-bezier(x1, y1, x2, y2)` to the next keyframe, with each control point in thousandths.
    /// `x1` and `x2` lie in 0 to 1000; `y1` and `y2` may leave it, so the target overshoots.
    CubicBezier {
        /// First control point, along the source.
        x1: i32,
        /// First control point, along the target.
        y1: i32,
        /// Second control point, along the source.
        x2: i32,
        /// Second control point, along the target.
        y2: i32,
    },
}
```

A keyframe's curve covers the stretch to the next keyframe, as in CSS `@keyframes`, so the last keyframe's curve is
never read. Before the first keyframe and after the last, a drive holds the nearest keyframe's target. Drives compose as
CSS's `translate`, `rotate` and `scale` do, after layout and about the node's center, with two drives on one property
adding offsets and rotations and multiplying scales, and opacity multiplying the node's own. A node rotated about X or Y
is seen in perspective from three times its longer side. The core holds the reference evaluation the hosts' tests check.
A node whose effective opacity is 0 takes no touches, so a hidden face cannot be pressed.

`Pressed` is a value the host writes for the node that carries the drive, with no inputs, no `SetValue` and no
`Settled`. It rests at 1 from the moment the host decides a touch is the node's, by the rule it uses for its own buttons
on that surface, and at 0 again on the lift, on a cancel, or when the finger leaves the node past the host's slop. A pan
on the node does not end the press, several fingers count as one, and an accessibility action never presses. The reading
moves between its rests with its `animation`, interrupted from where it draws as a value is.

A pan moves a value, drives follow it every frame, and the value settles. Only `Began`, `Lifted` and `Settled` reach the
worker, on the action stream, and the worker sends nothing back for the value.

```mermaid
sequenceDiagram
  participant Person
  participant Host
  participant Core as Core (one object per body)
  participant Worker

  Worker->>Core: tree: Value "turn" initial 0 with a travel Pan, Drives from "turn"
  Core->>Host: checked tree, start "turn" at 0
  Person->>Host: finger down, moves along the pan's axis
  Host->>Core: pan began on "turn"
  Core-->>Worker: Began
  loop every finger move
    Host->>Core: pan moved: travel, node size
    Core->>Host: draw "turn" at 0.37
    Note over Host: evaluates every drive at 0.37 and draws the frame
  end
  Person->>Host: finger up
  Host->>Core: pan ended: travel, node size
  Core-->>Worker: Lifted
  Core->>Host: animate "turn" to 1 with its animation
  loop every frame until the animation ends
    Note over Host: plays the animation, evaluates the drives, draws
  end
  Host->>Core: animation to 1 finished
  Core-->>Worker: Settled { value: 1 }
  Worker->>Worker: side = 1
  Worker->>Core: SetValue "turn" = 0 with a spring, from a button
  Core->>Host: animate "turn" to 0 with that spring
  Host->>Core: animation to 0 finished
  Core-->>Worker: Settled { value: 0 }
```

A tap, a paint reaching a step, an accessibility action and a `SetValue` all join this flow at the animation step: the
core answers with the rest to animate to, and the host reports when it finishes. The worker hears `Settled` for each of
them and sends nothing back for the value. It keeps the rest in its own state. The state resets to `initial` on the next
stream.

A material argument is a drive target too. The [Materials](materials.md) `Parameter` enum gains one variant, which fills
a `float` parameter every frame with the keyframes' target over 1000:

```rust
pub enum Parameter {
    // Float to SamplerVec4, as in Materials.
    /// A `float` parameter the host fills every frame from a source, through keyframes.
    Driven {
        /// What the keyframes read.
        source: Source,
        /// Ascending in `at`.
        keyframes: Vec<Keyframe>,
    },
}
```

A layer with a `Driven` argument whose source is a value draws when the value moves, and one whose source is the tilt or
a clock draws every frame, under the materials step-down rules. A material that reads `sl_tilt` or `sl_time` itself
keeps doing so.

A material argument follows a source on the host alone. The core resolves the material with the tree, and the worker
hears nothing while the argument moves.

```mermaid
sequenceDiagram
  participant Worker
  participant Core
  participant Host
  participant Sensor as Motion sensor
  participant GPU

  Worker->>Core: tree: Materials layer, argument Driven { Tilt Horizontal, keyframes }
  Core->>Core: check the tree, fetch and check the material, translate it for the platform
  Core->>Host: checked tree and resolved material
  Host->>GPU: compile the material
  loop every frame while the node is on screen
    Sensor->>Host: tilt
    Note over Host: evaluates the keyframes at the tilt into one float
    Host->>GPU: set the parameter, draw the layer
  end
  Note over Host,GPU: a Driven argument from a value draws only when the value moves
```

With reduced motion on, the tilt reads 0 and a clock reads 0, as material inputs do, and a pressed reading jumps between
its rests.

### Transitions

A product's state changes often show up as a node that appears, a node that goes, or a colour that changes. For example,
a badge shown when a payment starts, a row removed from a list, or a status turning from pending to paid. Values and
drives cannot animate these. A drive moves a node the tree keeps, so a node the product drops has nothing left to drive,
and the host must keep drawing it to animate it out. A node a tree adds has no earlier state for a value to start from.
Without transitions, a product would keep every node that might appear in each tree, hidden at opacity 0 and still
taking room in the layout, and stack copies of a node in each colour to cross-fade between them.

A transition covers these three changes for one node. The product only sends trees. The host compares each new tree with
the one before, finds the node by its transition's `id`, and animates the difference. Nothing is reported to the
product.

```rust
/// How a node enters, leaves and changes between trees.
pub struct Transition {
    /// Matches the node across trees. Unique among the tree's transitions.
    pub id: String,
    /// The pose the node appears from when a tree first holds the id.
    pub enter: Option<Pose>,
    /// The pose the node leaves to when a tree no longer holds the id.
    pub exit: Option<Pose>,
    /// Whether a change of the node's drawn properties between trees animates.
    pub change: bool,
    /// The timing of all three.
    pub animation: Animation,
    /// Milliseconds the `enter` holds its `from` pose before it plays. Zero when absent from JSON.
    pub delay_ms: u32,
}

/// The pose a node enters from or exits to. A part left out is as the tree draws it.
pub struct Pose {
    /// Opacity, in thousandths.
    pub opacity: Option<u16>,
    /// Scale about the node's center, in thousandths of its size.
    pub scale: Option<u16>,
    /// Moved along one axis until it lies just past this edge of its parent.
    pub slide: Option<Edge>,
}

/// An edge of a parent.
pub enum Edge {
    /// The top edge.
    Top,
    /// The bottom edge.
    Bottom,
    /// The leading edge.
    Start,
    /// The trailing edge.
    End,
}
```

The host matches a transition by its `id` anywhere in the tree, so a node keeps its identity when it moves to another
parent. Comparing two trees, the host plays one of three things for each id:

| The id is in              | The host plays                                                           |
| ------------------------- | ------------------------------------------------------------------------ |
| The new tree only         | `enter`: the node starts in that pose and moves to how the tree draws it |
| The previous tree only    | `exit`: the node moves from how it last drew to that pose, then goes     |
| Both, with a drawn change | With `change`, the change; otherwise it jumps                            |

Entering:

- The node takes its place in the layout at once, and its siblings move to make room without animating.
- It takes touches from the first frame, in the place the tree puts it.
- The first tree on a render stream plays no `enter`, so a body coming on screen is drawn as it is, as values start at
  their `initial`.

Leaving:

- The host keeps drawing the node as it last drew, at its last place and in its last order among its siblings, while
  `exit` plays, then removes it.
- The node leaves the layout at once, so its siblings close the gap without animating while it exits over them.
- It takes no touches while it exits.

Changing:

- `change` animates the node's resolved layout and drawing when they differ between the two trees: its size, margin and
  padding, its corner radius, its background and border colours, and its opacity, from the previous tree's result to the
  new one. The layout around the node follows it every frame, unlike on enter and exit, where it moves at once.
- A change of content, such as text, an image jumps, and text is laid out once for the new size rather than reflowed
  every frame.
- A colour moves between the host's resolved colours for the two tokens.

Timing and interruption:

- `animation` times all three. A `Timed` curve and a `Spring` move the node as they move a value.
- A new tree that arrives while a transition plays starts the next one from what the host draws at that moment, so the
  node never jumps back. A node that enters while its previous drawing still exits starts its `enter` from where the
  exit had reached.
- When a node with a transition enters or leaves inside another that enters or leaves in the same tree, both play, and
  the inner pose composes with the outer's: opacities and scales multiply, offsets add.
- `delay_ms` holds an `enter` in its `from` pose before it plays, so a node inside an entering parent can follow it. An
  `exit` and a `change` play at once.

A transition composes with drives on the same node: opacity and scale multiply, and offsets add. With reduced motion on,
`enter` and `exit` fade whatever their pose after any delay, and changes jump. A host that cannot animate a change draws
the new tree as it is.

### Events and capabilities

Every outcome reaches the product as the payload on the action the value declares, SCALE-encoded in
`HostRendererActionSubscribeItem::payload`.

```rust
/// What a value reports, as the payload on its action.
pub enum MotionEvent {
    /// A finger took the value. The value may move before the next event.
    Began,
    /// The value came to rest, after an input, an accessibility action or a `SetValue`.
    Settled {
        /// The rest, in steps.
        value: i32,
    },
    /// The finger left the value.
    Lifted,
    /// Something else took the press, and the value returned to where the pan began.
    Cancelled,
    /// The stroke a `SnapshotMask` asked for.
    Mask {
        /// A one-channel PNG at the host's drawing resolution, 1 painted and 0 not.
        image: Vec<u8>,
    },
}
```

`Began`, `Lifted` and `Cancelled` are about the finger: every `Began` is closed by exactly one of the other two.
`Settled` is about the value and comes whenever a rest is reached, before `Lifted` for a step reached with the finger
down and after it for a release whose animation ends later. A cancelled gesture reaches no new rest and sends no
`Settled`. A tap sends no `Began`.

The payload reaches only the product that declared the action, so an SDK that does not know `MotionEvent` never receives
one.

A product asks for each part before sending a tree that uses it, because a host that does not know a modifier fails to
decode the tree. `HostFeatureSupportedRequest` gains one variant:

```rust
pub enum HostFeatureSupportedRequest {
    // Chain and Materials, as today.
    /// Ask whether the host draws one part of renderer motion.
    RendererMotion(MotionFeature),
}

/// A part of renderer motion a host draws.
pub enum MotionFeature {
    /// `Value` without inputs, `SetValue`, and `Drive` from values and clocks.
    Values,
    /// `Transition`.
    Transitions,
    /// `Input::Tap`.
    Tap,
    /// `Input::Pan` with `Moves::Travel`.
    Travel,
    /// `Input::Pan` with `Moves::Paint`, and `SnapshotMask`.
    Paint,
    /// `Source::Tilt`.
    Tilt,
    /// `Source::Pressed`.
    Pressed,
    /// `Parameter::Driven` and `ImageRef::Mask`.
    MaterialDrives,
}
```

### Core and host

The core decides every outcome a product can observe, and the host draws every frame. Each rule exists once, in the
core, so two hosts cannot disagree about an outcome, and the core keeps no clock.

The split, by concern:

| Concern                                                               | Owner |
| --------------------------------------------------------------------- | ----- |
| Checking a tree against the motion limits                             | Core  |
| Starting a value when its id appears, and applying `SetValue`         | Core  |
| Turning a pan's travel or painted share into a value, and the rest    | Core  |
| Stepping a value on a tap or an accessibility action                  | Core  |
| Counting the share a pan painted, on the grid                         | Core  |
| Encoding and deduplicating `MotionEvent`s                             | Core  |
| Encoding the stroke a `SnapshotMask` asks for                         | Host  |
| Choosing the haptics a frame plays                                    | Core  |
| Recognizing taps and pans, and sharing touches with the surface       | Host  |
| Playing an animation to a rest the core chose                         | Host  |
| Playing haptics before drawing the frame                              | Host  |
| Evaluating drives, reading the tilt, the clock and the press, drawing | Host  |
| Drawing strokes into the mask texture, transitions and fades          | Host  |

A native host keeps one core object per drawn body. It hands the object each new tree, each `SetValue` and each input as
it happens, such as a pan's travel or a finger's sample over a painted node, in one synchronous call on the thread that
draws the body, before it draws, and the object answers in that call with the value to draw, the rest to animate to, and
the actions to send. The host reports when an animation finishes, and the core decides whether that is a `Settled`.

A tree that arrives during a touch keeps the touch. The host re-measures the node, maps later samples into its new frame
and converts further travel at its new size, while the travel counted, the stroke painted and the cells covered so far
stand. A sample outside the node's bounds paints nothing, and `Pressed` follows the finger as it would on any other
move.

The core checks each tree before a host draws it, beside its check of inline images, visiting nodes depth first, parents
before children, values before the drives that read them. The limits are per tree, which is one body. What fails a check
is dropped, and the tree draws without it rather than failing the stream:

- A value is dropped when its id repeats an earlier value's, when its `min` is above its `max`, or past the first 32
  values.
- An input is dropped when its value already has an input of that kind, when it is a travel pan without an axis or with
  a `distance` of 0, when it is a paint pan with a `per_step` of 0 or above 1000 or past the fourth paint pan in the
  tree, or when its `commit_at` is above 1000.
- A drive is dropped when its source names no remaining value, when its source is a value or a clock with a period of 0,
  when its keyframes are empty, more than 16 or not strictly ascending in `at`, when a Bézier `x1` or `x2` lies outside
  0 to 1000, or past the first 64 drives.
- A `Driven` argument that fails a drive's check makes its `Materials` node fall back with `InvalidStack`, as any wrong
  argument does.
- A transition is dropped when its id repeats an earlier transition's, or past the first 16 transitions.
- A `SetValue` is dropped when its id names no value in the current tree, and a `SnapshotMask` when its id names no
  value with a paint pan or the value declares no action.

Each surface owns at most one axis, along which its own scrolling or dismissal moves:

| Surface                        | Owned axis |
| ------------------------------ | ---------- |
| `ChatMessage`                  | Vertical   |
| `ChatRoomFooter`               | None       |
| `InputWidget`                  | Horizontal |
| `PocketCard`, `PocketCardBack` | None       |
| The expanded Pocket card       | Vertical   |

On a surface that owns an axis, a pan takes the finger by its `claim`, and the host judges the first movement's
direction by its own slop and angle. A travel pan along the owned axis with `Across` never takes the finger, so the tree
draws at the values the host has, and accessibility actions still work.

## Trade-offs

- Values belong to the host, and a tree only starts them. This is needed to avoid reconcilation issues due to async
  communication between host and worker: a tree that declared the current value on every send would need to say which
  rest it answers, or two rests before the worker replies would move the value backwards. A command the product sends
  when it means to move a value has no echo to reconcile, at the cost of one item kind on the render stream.
- The sources a drive reads and the inputs that move a value are closed sets in this version.

## Prior art

Three ways a product's motion reaches a native renderer, and what each costs:

|                                            | Telegram widgets, Bot API 10.4                                                                                                                                                                                                                                                                                                                                                                     | WeChat Skyline                                                                                                                                                                                                                                                                         | Renderer motion                                                                                                                                                                                                                                                                    |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| How product logic meets native rendering   | Product JavaScript runs in QuickJS on its own thread against a DOM shim. Every element, style and canvas call is validated against a fixed profile and drawn by the client's renderer. Pointer events, timers and animation frames cross the thread back. 300 ms of JavaScript per second, 500 ms per task, 8 MB, 2000 nodes. Off screen the widget is destroyed and only bot-held state survives. | Product JavaScript builds the tree on a logic thread. Declarative motion is a CSS subset. Per-frame logic is a worklet: product functions in a second JavaScript runtime on the render thread, writing shared values bound to nodes, called synchronously per gesture event and frame. | The product sends a closed-vocabulary tree and `SetValue` commands from its worker. The host owns values and animations, the core decides every outcome in one synchronous call per frame, and discrete events return on the action stream. No product code on the frame path.     |
| Effort to port existing JavaScript effects | Low for DOM, CSS and Canvas 2D code within 32 KB uncompressed and 4 KB compressed, with no libraries, network, keyboard or 3D transforms. A frame-driven effect runs as written, on the JavaScript thread, with a thread hop per pointer event.                                                                                                                                                    | Low for app logic, which runs unchanged. A per-frame effect is rewritten as a worklet: no DOM, no closures over mutable state, `runOnJS` for anything outside.                                                                                                                         | None of it ports as code. An effect is re-expressed as values, drives, transitions and materials. App logic stays in the worker unchanged.                                                                                                                                         |
| Extensibility to native features           | Gestures through pointer events, with `touch-action` deciding what the chat keeps and vertical always the chat's. No gyroscope. Canvas 2D only, no WebGL. Haptics. Extending widens the profile and the shim in every client, each widening attack surface on an in-process engine.                                                                                                                | Tap, pan, drag, scale, long press and force press with tag-based negotiation and per-move callbacks. Gyroscope on the logic thread, not in worklets. Canvas on the logic thread, no shader access. Extending is a worklet API added for developers WeChat reviews.                     | Tap and pan with travel and paint, `claim` for negotiation, `Pressed`, the tilt source, materials with shader code from Bulletin and `Driven` arguments, haptics on rests and steps. Extending is an enum variant, a core rule and two host implementations, additive on the wire. |
| What draws the pixels                      | An HTML engine inside the message bubble, with the chat's palette as CSS variables.                                                                                                                                                                                                                                                                                                                | WeChat's own engine, which imitates the platform's text, scrolling and gestures.                                                                                                                                                                                                       | The platform toolkit, from the host's design system, so text, controls, scrolling, accessibility and animations are the platform's own.                                                                                                                                            |

## Open questions

- Product-defined motion, where the product computes what the host draws every frame, is out of scope and will be
  proposed separately.

- Particles are out of scope and will be proposed separately. Each one needs its own birth and lifetime, which is state
  the host would own, and nothing here holds host state beyond a value and a stroke. A later proposal can add them as a
  shader fed by a source that reads the seconds since a value's rest and a mask image that carries each pixel's age, or
  as an emitter the host simulates.

## Appendix: product examples

The examples use the React renderer of the Product SDK. Its props mirror the wire types with plain numbers, and the
names are illustrative. `setValue(id, step, animation?)` sends a `SetValue` on the body's stream, with the value's own
animation when none is given; it is the only way a product moves a value, since a re-render repeats `initial` and the
host ignores it. Each shows what the product declares, what the host does on its own, and what the product hears.

### Animation on tap

A heart that pops on each tap. The value counts taps, and the drive reads it with a period of 1, so every step replays
the same keyframes.

```tsx
<Box
  value={{
    id: "like",
    initial: likes,
    inputs: [{ tap: {} }],
    animation: { timed: [400, "Linear"] },
    action: "like",
  }}
  onValue={(event) => event.tag === "Settled" && setLikes(event.value)}
  drive={[
    {
      source: { value: { id: "like", period: 1 } },
      property: { scale: {} },
      keyframes: [
        { at: 0, value: 1 },
        { at: 0.3, value: 1.3 },
        { at: 1, value: 1 },
      ],
    },
    {
      source: { pressed: { animation: { spring: [200, 0] } } },
      property: { scale: {} },
      keyframes: [
        { at: 0, value: 1 },
        { at: 1, value: 0.9 },
      ],
    },
  ]}
>
  <Image source={heart} />
</Box>
```

The heart shrinks to 0.9 while the finger is down and springs back on the lift, and nothing reaches the product for
that. A tap steps the value from `likes` to `likes + 1`, and the host runs it over 400 ms, so the scale reads 1, 1.3, 1.
The product hears `Settled { value: likes + 1 }` and redraws with the new count; the redraw repeats `initial`, which
moves nothing.

### Turning a card

Both faces under one value. A pan of one card width to the left moves one step, a step is half a turn, and the faces
swap at the quarter turn, where the card is edge-on.

```tsx
<Box
  value={{
    id: "turn",
    initial: side,
    animation: { spring: [500, 150] },
    action: "turn",
    label: "Turn over",
    haptics: { rest: "Light" },
    inputs: [
      { pan: { axis: "Horizontal", moves: { travel: { distance: -1000, unit: "Node" } }, maxStepsPerGesture: 1 } },
    ],
  }}
  onValue={(event) => event.tag === "Settled" && setSide(event.value)}
>
  <Box drive={[turn(0), shown(1)]}>
    <Front onTurn={() => setValue("turn", side + 1)} />
  </Box>
  <Box drive={[turn(-180), shown(0)]}>
    <Back onTurn={() => setValue("turn", side + 1)} />
  </Box>
</Box>;

const turn = (from: number) => ({
  source: { value: { id: "turn", period: 2 } },
  property: "RotationY",
  keyframes: [
    { at: 0, value: from },
    { at: 2, value: from + 360 },
  ],
});
const shown = (atRest: number) => ({
  source: { value: { id: "turn", period: 2 } },
  property: "Opacity",
  keyframes: [
    { at: 0, value: atRest, curve: "Step" },
    { at: 0.5, value: 1 - atRest, curve: "Step" },
    { at: 1.5, value: atRest },
  ],
});
```

The host turns the card under the finger and springs it to the nearest side. `side` counts turns and the face shown is
`side % 2`; the drives never see the count, since they read the value with a period of 2. A button that calls `setValue`
moves the value one step, and the host animates the same turn and reports `Settled`, which sets `side`.

### Dragging to confirm

A knob that slides along its track. The value is 0 at the start and 1 at the end, and a pan across the track's room
moves it one step.

```tsx
<Box fillMaxWidth background="surface">
  <Box
    value={{
      id: "confirm",
      initial: confirmed ? 1 : 0,
      min: 0,
      max: 1,
      animation: { spring: [300, 0] },
      action: "confirm",
      label: "Confirm",
      haptics: { rest: "Success" },
      inputs: [
        {
          pan: {
            axis: "Horizontal",
            moves: { travel: { distance: 1000, unit: "ParentRoom", commitAt: 1000, settle: "OnReach" } },
          },
        },
      ],
    }}
    onValue={(event) => event.tag === "Settled" && event.value === 1 && confirm()}
    drive={{
      source: { value: { id: "confirm" } },
      property: { translation: { axis: "Horizontal", unit: "ParentRoom" } },
      keyframes: [
        { at: 0, value: 0 },
        { at: 1, value: 1 },
      ],
    }}
  >
    <Knob />
  </Box>
</Box>
```

The knob confirms the moment it reaches the end, with the finger still down, and reports `Settled { value: 1 }`. A
release anywhere short of the end springs back to 0 and reports `Settled { value: 0 }`. A pan to the left holds the knob
at the start. A slider with stops uses the same value with more steps, ends at its first and last stop, `OnRelease`, and
a `Tick` on `step`.

### A material on tilt and time

A foil card whose highlight follows the tilt, whose shimmer sweeps every three seconds, and which leans slightly with
the phone.

```tsx
<Box
  drive={[
    {
      source: { tilt: "Horizontal" },
      property: "RotationY",
      keyframes: [
        { at: -1, value: -8 },
        { at: 1, value: 8 },
      ],
    },
    {
      source: { tilt: "Vertical" },
      property: "RotationX",
      keyframes: [
        { at: -1, value: 8 },
        { at: 1, value: -8 },
      ],
    },
  ]}
>
  <Materials
    layers={[
      {
        material: FOIL,
        args: [
          driven({ tilt: "Horizontal" }, [
            { at: -1, value: 0 },
            { at: 1, value: 1 },
          ]),
          driven({ time: 3000 }, [
            { at: 0, value: 0 },
            { at: 3, value: 1 },
          ]),
        ],
      },
    ]}
  >
    <CardArt />
  </Materials>
</Box>
```

The host reads the tilt and the clock every frame and fills both arguments, and nothing reaches the product. With
reduced motion on, the card holds still and the material draws its still frame.

### A scratch card

A prize under a cover the person scratches off. The value is 0 while covered and 1 once revealed, and once 60 percent of
the cover is erased it moves to 1, which fades out the rest.

```tsx
<Box>
  <Prize amount={prize} />
  <Box
    fillMaxWidth
    fillMaxHeight
    value={{
      id: "cover",
      initial: revealed ? 1 : 0,
      min: 0,
      max: 1,
      animation: { timed: [300, { cubicBezier: [0.42, 0, 0.58, 1] }] },
      action: "cover",
      label: "Reveal",
      inputs: [{ pan: { moves: { paint: { brush: { round: { radius: 18 } }, perStep: 600 } } } }],
    }}
    onValue={(event) => event.tag === "Settled" && event.value === 1 && setRevealed(true)}
    drive={{
      source: { value: { id: "cover" } },
      property: "Opacity",
      keyframes: [
        { at: 0, value: 1 },
        { at: 1, value: 0 },
      ],
    }}
  >
    <Materials layers={[{ material: SCRATCH_FOIL, args: [{ tag: "SamplerFloat", value: { mask: "cover" } }] }]}>
      <Cover />
    </Materials>
  </Box>
</Box>
```

The cover is erased under the finger on the device, and the value is the share erased, so a hint could fade from it. The
material reads the painted stroke to draw flaking edges, and without materials the plain `Cover` is erased the same way.
The product hears `Settled { value: 1 }` once and keeps the result in its own state, so the cover starts at 1 on the
next stream. A tap reveal is the same value with `{ tap: {} }` among its inputs, and a dissolve is a material's
threshold driven from the value through a `Driven` argument.

### A status that appears, changes and leaves

A payment card that fades in with a badge that pops in a beat after it, changes colour when the payment is paid, and
fades out when the product clears it. The product only sends trees.

```tsx
{
  payment && (
    <Box
      transition={{
        id: "payment",
        enter: { opacity: 0 },
        exit: { opacity: 0 },
        change: false,
        animation: { timed: [250, "Linear"] },
      }}
    >
      <Summary payment={payment} />
      {status !== "none" && (
        <Box
          transition={{
            id: "status",
            enter: { opacity: 0, scale: 600 },
            exit: { opacity: 0 },
            change: true,
            animation: { spring: [350, 200] },
            delayMs: 150,
          }}
          background={status === "paid" ? "success" : "warning"}
        >
          <Text>{status === "paid" ? "Paid" : "Pending"}</Text>
        </Box>
      )}
    </Box>
  );
}
```

When the card first appears with a pending payment, it fades in over 250 ms and the badge holds invisible at 60 percent
for 150 ms, then fades and grows in inside it. From pending to paid, the badge's background moves from the warning
colour to the success colour, and the text jumps. From paid to no badge, it fades out while the layout around it closes
at once. Nothing reaches the product.
