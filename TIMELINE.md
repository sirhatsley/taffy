# Timeline

Status: draft 3, 2026-12-28. Companion to `DESIGN.md`. This covers how the timeline behaves, not how it looks.

## 1. Idea

The timeline shows **layers**, not nodes. A layer can hold different nodes at different times. The graph shows how layers are connected. Both are views of the same project, so a change in one appears in the other.

## 2. Terms

| Term | Meaning |
|---|---|
| **Group** | A row that contains other rows. A group node in the graph. |
| **Layer** | A row that holds blocks. One node in the graph, whatever its blocks contain. |
| **Block** | A placement of a node or node group on a layer for a range of frames, such as `legs-1`. Several blocks can place the same node. |
| **Drawing block** | A block made of a stroke node and a fill node. |
| **Cel** | One picture inside a drawing block, shown for one or more frames. |
| **Keyframe** | A stored value of an animated parameter. Not the same as a frame. |

## 3. Layers in the graph

A layer appears in the graph as **one node**. Its output is whichever block is active on the current frame.

This means wiring is done once per layer. If `torso` later gains a second block, `torso-2`, it is already connected to the torso deformer.

- All blocks on a layer must have the same inputs and outputs. The first block sets them.
- Blocks on the same layer cannot overlap.
- Opening a layer node in the graph shows the nodes inside the block on the current frame.
- Grouping layers in the graph groups their rows on the timeline, and the other way round.

## 4. When a node is active

| Node | Active |
|---|---|
| Block on a layer | Only on the frames it covers |
| Effect set to "always active" | On every frame. Between its blocks it goes on from the one before. Default for effects made in the graph |
| Node that is only in the graph, such as a composite | On every frame, unless "always active" is turned off |

On frames where nothing is active:

- a **source** layer, such as a drawing, outputs nothing;
- a **modifier** layer, such as a deformer, passes its input through unchanged.

Without the second rule, a drawing would vanish wherever its deformer had no block.

## 5. Drawing blocks and cels

- "Add new drawing" creates a block one frame long, named after its layer: `legs-1`, `legs-2`.
- The drawing group owns the cels. Each block owns a list of which cel shows on which frame. The stroke and fill nodes both follow that list, so their cels always have the same names and cannot drift apart.
- Lengthening a block holds its last cel. A walk cycle adds cels to those frames; a held torso doesn't.

### Drawing on a held frame

- **Normally:** edits the held cel, so the change shows on every frame that holds it.
- **With "auto-create cels" on:** starts a new cel at that frame, which holds until the next cel or the end of the block. On the first frame of a cel, drawing edits that cel as usual.
- **Where the layer has no block:** with auto-create on, drawing creates a new block. With it off, nothing is drawn and the app shows a hint.
- **"New cel"** does the same by command, whichever mode is on.
- Auto-create applies to strokes only. Filling always edits the current cel, otherwise a fill could create an empty stroke cel. *(Proposed.)*

### Looping

- A block has a **content length** and a **visible length**. When looping is on, the content repeats to fill the visible length. When it is off, the last cel or value holds.
- Repeats show the same cels, so editing one changes every repeat.
- A whole group can loop, so a walk cycle's legs, arms and torso repeat together.
- Any block can loop, including deformers. Keyframes blend from the last back to the first across the repeat, so motion doesn't jump. *(Proposed.)*

### Copying

A copied block refers to the **same nodes and cels** as the original, but its placement is independent.

| Shared by all copies | Separate for each block |
|---|---|
| Strokes and fills in each cel | Position and visible length |
| Node parameters and their keyframes | Which cel shows on which frame |
| Rest pose | Looping |

- Redrawing a cel changes it in every copy.
- A new cel made in one copy joins the shared set, but only appears in the block where it was made.
- An effect is only ever on one layer. A copy of its block on another layer gets a node of its own.
- "Make unique" gives a block its own copies of the nodes and cels. *(Proposed.)*
- Deleting a block never deletes its nodes or cels. Unused ones are cleared separately (see `DATA_MODEL.md`).
- Copies can be placed on other layers. The same node may then be active twice on one frame, at different points in its animation.

## 6. Time inside blocks

A node can also choose the drawings of a block, as Lip-Sync does from a sound. It goes by the frames of the scene, so moving the block doesn't move the mouths away from the voice.

Keyframes and cel lists are measured from the start of the block, so copies of a node play from their own start. Moving a block moves its animation with it. Keyframes on always-active nodes are relative to the group that contains them. Moving a group moves everything inside it.

### Animating on twos

A scene can change its rate at any frame. "On twos" from frame 9 means that frames 9 and 10 show the picture of frame 9, frames 11 and 12 that of frame 11, and so on until the next change. This holds everything, including keyframes, and leaves blocks and cels where they are.

## 7. Automatic wiring

An animator should see their drawing without opening the graph.

- Every group has a pass-through composite node, and shows its result.
- A new layer is wired to its group's composite automatically, even if there are effects between the composite and the output.
- An automatic wire is removed when the layer's output is wired somewhere else. Otherwise the torso would be drawn twice: once deformed and once not.
- Automatic wires are darker than manual ones in the graph. A manual wire is never removed automatically.

## 8. Order

Rows higher in the timeline are in front. Row order sets input order wherever layers meet, which decides depth when z is equal. A z offset on a layer overrides this and can be animated, for example to swing an arm from front to back.

## 9. Several wires into one input

In the scenario, the torso and both arm deformers all feed the torso deformer. An effect takes one input, so a composite in front of it joins them, in row order. Only composites accept several wires.

## 10. Rest poses

A deformer block has **one rest pose**, set where the block begins. When the artwork is redrawn, the animator starts a new deformer block with a new rest pose.

This replaces the earlier idea of a rest pose per drawing, which does not work when several drawings feed one deformer.

## 11. The scenario

**Timeline**, front to back:

```
Character                (group)
|-- Torso                (group)
|   |-- Right arm        right arm-1, one held cel
|   |-- Torso            torso-1, one held cel
|   |-- Left arm         left arm-1, one held cel
|   |-- Torso deformer   curve deformer block, keyframed
|   |-- Right arm deformer
|   `-- Left arm deformer
`-- Legs                 legs-1, 8 frames of cels
```

**Graph**, inputs indented under the node they feed:

```
Character composite
|-- Torso composite
|   `-- Torso deformer
|       `-- Composite
|           |-- Right arm deformer
|           |   `-- Right arm
|           |-- Torso
|           `-- Left arm deformer
|               `-- Left arm
`-- Legs
```

| Step | What happens |
|---|---|
| 1-2 | An empty group and its composite are created |
| 3 | `legs` is wired to the character composite; `legs-1` is one frame long |
| 4-5 | `legs-1` grows to 8 frames and gains cels; fills use the same cel names |
| 6-7 | The torso, arms and legs all show without opening the graph |
| 8 | Deformer layers exist but have no input, so they output nothing |
| 9 | Each new wire replaces an automatic one. Arms bend with their own deformer, then follow the torso's |

## 12. Effect on the compiler

- Active blocks are chosen on the CPU each frame.
- A modifier with no active block is left out of the chain, which changes the program needed. The timeline is known in advance, so every combination it uses can be compiled before playback.
- Block changes otherwise only change data.
- Parameters are evaluated once per node **and block time**, because copies of a node can be active together. They share a program but use separate parameter slots.

## 13. Deferred

Deformer behavior, including how arms follow a torso, waits until deformers are designed.
