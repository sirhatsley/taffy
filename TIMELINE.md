# Timeline

Status: draft 4, 2026-12-29. Companion to `DESIGN.md`. This covers how the timeline behaves, not how it looks.

## 1. Idea

The graph shows **nodes** and how they are connected. The timeline shows **layers**, which decide when nodes are active. A layer can hold different nodes at different times, and each of them is a node of its own in the graph. Both are views of the same project, so a change in one appears in the other.

## 2. Terms

| Term | Meaning |
|---|---|
| **Group** | A row that contains other rows. A group node in the graph. |
| **Layer** | A row that holds blocks. It isn't in the graph itself; the nodes on it are, with its name on them. |
| **Block** | A placement of a node or node group on a layer for a range of frames, such as `legs-1`. Several blocks can place the same node. |
| **Drawing block** | A block made of a Brush node, a Fill node and other parts, or of one such node alone. |
| **Cel** | One picture inside a drawing block, shown for one or more frames. |
| **Keyframe** | A stored value of an animated parameter. Not the same as a frame. |

## 3. Layers in the graph

Everything that a layer's blocks place is in the graph all the time, under its own name: a drawing such as `legs-1`, or an effect such as Transform. Below that is the name of its layer. What isn't active on the current frame is fainter.

**Each node has its own wires**, whatever layer it is on. Two effects on one layer can change different things. A layer only decides which of its nodes is active, never how they are connected. The one exception is two effects with the same wires that are active together, because one is always active: they follow each other, and the one with a block there comes last.

- A new node on a layer starts with the same wires as the one before it, or else the one after it. If `legs` gains a second drawing, `legs-2`, it is connected to the same deformer.
- An input takes several wires if they come from nodes on one layer, since only one of those shows at a time.
- Everything is on one layer at most. A copy on another layer is a node of its own, but a copied drawing goes on sharing its cels.
- Moving a block to another layer takes the node's wires along.
- An empty layer has nothing in the graph.
- Blocks on the same layer cannot overlap.
- A drawing, or any other group on a layer, can have layers of its own. They belong to that group alone, not to the others beside it. Opening its layer on the timeline shows them while the playhead is in the group's block.
- Opening a drawing in the graph shows the nodes inside it. While the playhead moves, the graph follows the selected layer from one drawing to the next.
- Grouping nodes in the graph groups their rows on the timeline, and the other way round. A layer is grouped as a whole.
- Deleting the last node on a layer deletes the layer, unless it has sounds.

## 4. When a node is active

| Node | Active |
|---|---|
| Block on a layer | Only on the frames it covers |
| Effect set to "always active" | On every frame, also where its layer shows something else. Between its blocks it goes on from the one before. Default for effects made in the graph |
| Node that is only in the graph, such as a composite | On every frame, unless "always active" is turned off |
| Drawing that is only in the graph | On every frame, with its first cel |
| Node inside a drawing or another group | With the group. So a node goes by its own block, or else by that of the group it is in, or else by the whole scene |

On frames where nothing is active:

- a **source**, such as a drawing, outputs nothing;
- a **modifier**, such as a deformer, passes its input through unchanged.

Without the second rule, a drawing would vanish wherever its deformer had no block.

If one drawing goes through two deformers that take turns, the idle one would add a second copy of it. So what an idle modifier passes on is left out where the same thing already arrives another way.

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
- On another layer, a copy gets nodes of its own, with their own settings. The cels of a drawing are still shared.
- "Make unique" gives a block its own copies of the nodes and cels. *(Proposed.)*
- Deleting a block never deletes its nodes or cels. Unused ones are cleared separately (see `DATA_MODEL.md`).

## 6. Time inside blocks

A node can also choose the drawings of a block, as Lip-Sync does from a sound. It goes by the frames of the scene, so moving the block doesn't move the mouths away from the voice.

Keyframes, cel lists, and the layers in a group are measured from the start of the block, so copies of a node play from their own start. Moving a block moves its animation with it. Keyframes on always-active nodes are relative to the group that contains them. Moving a group moves everything inside it.

### Animating on twos

A Hold node keeps showing the pictures that it gets. "On twos" from a marker on frame 9 means that frames 9 and 10 show the picture of frame 9, frames 11 and 12 that of frame 11, and so on until the next marker. What is before the node is asked for that frame, so its keyframes and springs are held as well, and blocks and cels stay where they are. Its markers are keyframes, and count from the start of its block, or of the scene if it is only in the graph.

## 7. Automatic wiring

An animator should see their drawing without opening the graph.

- Every group has a pass-through composite node, and shows its result.
- The first drawing on a layer is wired to its group's composite automatically, even if there are effects between the composite and the output.
- An effect that is added on the timeline goes between the composite and the output of its group, so at first it changes everything in the group. A second one comes after the first.
- "Connect to..." moves an effect to where it changes only what was connected: right after that, and before what came next. If a drawing went to the composite, the effect is now between the two. What was on either side of the effect before is connected.
- Deleting an effect after the composite never takes the rest of the group with it.
- What is added in the graph isn't connected to anything at first.
- An automatic wire is removed when the node's output is wired somewhere else. Otherwise the torso would be drawn twice: once deformed and once not.
- Automatic wires are darker than manual ones in the graph. A manual wire is never removed automatically.

## 8. Order

Rows higher in the timeline are in front. Row order sets input order wherever layers meet, which decides depth when z is equal. A z offset on a layer overrides this and can be animated, for example to swing an arm from front to back. A composite can also have an order of its own, for what the rows can't say (`PLAN.md`, "Graph view").

## 9. Several wires into one input

In the scenario, the torso and both arm deformers all feed the torso deformer. An effect takes one input, so a composite in front of it joins them, in row order. Only composites accept several wires from different layers.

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
| 3 | `legs-1` is wired to the character composite, and one frame long |
| 4-5 | `legs-1` grows to 8 frames and gains cels; fills use the same cel names |
| 6-7 | The torso, arms and legs all show without opening the graph |
| 8 | Each deformer comes after its group's composite, so for now it bends the whole group |
| 9 | Connecting something to a deformer moves it there. Arms bend with their own deformer, then follow the torso's |

## 12. Effect on the compiler

- Active blocks are chosen on the CPU each frame.
- A modifier with no active block is left out of the chain, which changes the program needed. The timeline is known in advance, so every combination it uses can be compiled before playback.
- Block changes otherwise only change data.
- Parameters are evaluated once per node. A node is on one layer, so it is active once at most.

## 13. Deferred

Deformer behavior, including how arms follow a torso, waits until deformers are designed.
