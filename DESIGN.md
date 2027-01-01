# Taffy: Design

Status: draft 7, 2026-12-29. See `PLAN.md` for progress. Visual UI design is out of scope for now. See also `COMPILER.md`, `TIMELINE.md` and `DATA_MODEL.md`.

Interface sketches show intent, not final Rust syntax.

## 1. Purpose

Taffy is a desktop studio for **hand-drawn vector animation**, where frame-by-frame drawing and deformation work together. Deformation is an in-betweening aid. Fully rigged characters are not the main target.

### Reference shot

An animator is in-betweening a character and doesn't want to redraw the torso on every frame. They move the torso to its own node, run it through a curve deformer for the in-betweens, and keep animating the rest of the character frame by frame on the original node. Section 9 follows this shot through the system.

## 2. Goals

1. **Resolution independent.** Shapes stay Bézier curves until the final sample. No polygons.
2. **Everything is a node, and every node is a plugin.** Built-in nodes use the public API.
3. **What you see is what you edit.** Tools, handles and pegs follow the same mappings as the pixels.
4. **Interactive first.** Show a rough image immediately, then refine it.
5. **Linear HDR throughout.** Convert for the display only in the viewer or exporter.
6. **Deterministic.** The same project and frame give the same image.
7. **Projects outlive plugins.** A missing plugin never destroys data.
8. **Failures are contained.** A node that can't answer returns a status. It never crashes the program or guesses.

## 3. Decisions

| Topic | Decision |
|---|---|
| Language and GPU | Rust with wgpu |
| Shader language | WGSL, for built-in nodes and plugins |
| Platforms | Native desktop: Windows, macOS, Linux |
| Rendering | 2D per-sample ray tracing on the GPU |
| Deformers | Chainable nodes placed after the drawing |
| Composite default | Pass-through |
| Depth | Every sample returns an integer z value, which may vary by position |
| Drawing | A group of nodes that share their cels, acting as one layer. It starts as a Brush and a Fill, and each project adds what it needs, such as a sketch. Several layers means several drawings and a composite |
| Fills | Stored as Bézier shapes, optionally with masks. Never carried over between frames |
| Project files | A folder of JSON files, with one folder per scene |
| Timeline | Rows are layers, which may hold different nodes over time |
| Groups | Several nodes can be shown as one in the graph view |
| Tool mapping | One exact point or an error status; never a guess |
| Unmappable nodes | Say so up front; must be bypassed before tools can reach nodes behind them |

## 4. Rendering

### 4.1 Sampling model

Every image node defines `sample(point, limit)`, which returns a color and a z value. `limit` is explained in section 4.5. A transform changes the point and samples its input. A blur averages several samples. A composite chooses between inputs.

A node may sample its input **any number of times**. A mirror or a self-overlapping deformer samples it more than once and combines the results. This is independent of whether tools can work through the node (section 5).

### 4.2 Two phases per frame

1. **CPU, once per frame:** evaluate parameters, pegs, curves, bounds and handles.
2. **GPU, per sample:** run the compiled graph.

Data flows only from phase 1 to phase 2. A peg can drive a transform on another branch; pixels cannot drive parameters.

### 4.3 Graph compiler

Shaders have no virtual calls or recursion, so nodes supply shader code and the compiler joins it into programs.

- Parameter values live in buffers. Changing a value never recompiles; rewiring does.
- Compiled programs are cached by graph structure, and drawings with the same structure share one.
- Nodes that read a neighborhood, such as blur, declare it. Their input is first rendered to a texture sized for the current zoom, so chained blurs don't multiply in cost.

See `COMPILER.md` for the full design.

### 4.4 Shapes

- Cubic Béziers are the editable source. They are converted to quadratics for rendering.
- Each sample casts a ray and counts curve crossings to decide inside or outside.
- Each drawing has a grid that lists the curves near each cell, so a sample tests only a few.
- A stroke is the area covered by a round brush that changes size along its centerline. Samples are tested against that directly, so no outline is needed.
- A stroke can have a brush: a flat nib or stamps, with edges, bristles and grain. These are curves and formulas too, never pictures, and are kept as settings beside the curve.
- The Slug algorithm is useful prior art. Its patent has been dedicated to the public domain.

### 4.5 Depth and compositing

**Every sample carries its own z.** It can vary by position, so one plugin node can produce content at many depths. z is an integer: float rounding in nested offsets was shown to put layers in the wrong order (see `COMPILER.md`).

`sample(point, limit)` returns the highest sample **below** `limit`, or empty if there is none. A composite uses it like this:

1. Ask each input for its highest sample, and apply that input's z offset.
2. Take the highest z.
3. If the result is not opaque, blend it, lower the limit to that sample, and repeat.

Opaque art finishes in one pass. The limit matters for soft or translucent art: without it, an input could report only its top sample, and an outside layer could not appear between that sample and what lies beneath it.

- **Ties:** equal z values are resolved by input order. The limit is therefore a z value plus an order index, so tied layers are not skipped.
- **Pass-through (default):** the composite passes the limit on, so its layers can interleave with layers outside it.
- **Flattened:** the composite blends everything and returns one sample with one z.
- **Declared range:** nodes state the z range they can produce. When each input has a constant z, the compiler sorts them in advance and skips the search.

Nodes declare whether they **preserve** or **flatten** depth. Preserve means the node treats each layer independently, as a transform does. A node that mixes neighboring samples, such as blur, flattens it. So does group opacity. A flattening node returns one z, by default the highest its input can produce.

### 4.6 Quality, speed and color

- Several jittered samples per pixel, accumulated over time: about 1-4 while interacting, more when idle or exporting. Motion blur can share these samples.
- Sample patterns are seeded, so output is repeatable.
- The screen is tiled. Each tile evaluates only layers whose bounds touch it.
- Color is premultiplied linear RGBA: 32-bit float in shaders, 16-bit float in textures.

## 5. Mapping points for tools

Tools need to convert points between the viewport and a node's own space. This is separate from rendering.

| Mapping | Used for |
|---|---|
| `to_input` (output to input) | Drawing, dragging handles, picking |
| `to_output` (input to output) | Showing handles, reading pegs, baking |

### 5.1 Declared support

Each node declares its support for each direction before any point is mapped:

- **Supported:** calls normally return a point, but individual points may still fail.
- **Unsupported:** the node can never give a correct point. A mirror that combines two copies is one example. A plain horizontal flip is supported, because each point has exactly one source.

An omitted mapping counts as unsupported.

### 5.2 Result of a mapping

```
MapResult =
    Point(p)       exactly one answer
    Ambiguous      several answers
    Outside        no answer at this location
    Unsupported    this node never maps points
```

Nodes must not pick one of several answers. In a chain, the first result that is not `Point` stops the mapping and is returned with the ID of the node responsible.

### 5.3 What the program does

| Situation | Behavior |
|---|---|
| Unsupported node between the viewport and the target | Tools are unavailable on that target. The app names the blocking node and offers to bypass it. |
| Stroke or drag starts on a failed point | It does not start. The app shows why. |
| Stroke enters a failed area | It ends at the last valid point. What was drawn is kept. |
| Dragged handle enters a failed area | It stays at its last valid position. |
| Handle or peg cannot be mapped for display | It is hidden, and the node shows a warning. |
| `get_peg` receives a failure | It outputs an error status. Dependent nodes use their default value and show a warning. |

Rendering continues in every case.

### 5.4 Bypass for editing

Bypass is a viewport setting. It removes a node from the editing view and from tool mapping, but does not change the saved graph result or exports. The viewport must clearly show when a node is bypassed. A bypassed effect passes its input through. A bypassed drawing or group shows nothing.

### 5.5 Paths

A node can reach the viewer by several routes, for example when one drawing feeds two transforms or is copied to a second layer. A selection is therefore a node **and its path to the viewer**. Mappings follow that path.

## 6. Node contract

```
Node
  describe()                  ID, version, label and heading, inputs, outputs, settings, tools, shader,
                              how it treats depth, and how older versions become this one
  evaluate(ctx)               CPU: resolved values, pegs, curves
  bounds(ctx)                 area and z range this node can affect
  input_region(ctx, region)   input area needed
  shader                      GPU: sample(point, ctx) -> color; the compiler handles z and limit

  // optional
  to_input(point, ctx)        -> MapResult
  to_output(point, ctx)       -> MapResult
  overlay(ctx)                handles and lines
  on_drag(handle, point, ctx) -> parameter edits
  gesture(ctx), pointer(event, ctx) -> edits, saved data and art
  fields(ctx), field(input, ctx)  buttons and names beside the tools
  copy(ctx), paste(value, ctx), clear(ctx)
  output(name, ctx) -> value
```

- `ctx` carries time and pixel footprint. Time allows time offsets, onion skins and motion blur.
- Overlay items are in the node's output space. While a deformer's rest curve is being drawn or adjusted, the deformer does nothing, so both spaces are the same.
- Sockets carry typed values. Besides images, a node can pass **shapes** (vector curves), pegs and numbers. All of these except images are computed in the CPU phase, so a node can work with the curves of a Brush node.
- Pegs are named points on a drawing, mapped by each node between it and where they are used.
- A node can take a second image called `matte`, such as the shape that a cutter cuts with. What is connected there leaves the picture unless it also goes somewhere else.
- An input takes one wire, whatever its type. Only a composite's image input takes several, except that nodes on one timeline layer can share any input, since they take turns.

### Values as inputs

Built on 2026-12-29.

- **Every setting with a type is also an input** of the same name. With nothing connected, it uses the value typed on the node, or its keyframes. With a wire, it uses that, and the node hides the field, as in Blender. Switches and choices can't be connected.
- **Types:** image, number, point, color, peg, pegs (all of a drawing), transformation, shapes (strokes), timing (which drawing shows) and marks (moments). Each has its own socket color, and only matching types connect. The exceptions: a peg can be used as a point, and a point as a peg without angle or size. An input for marks takes a timing, where each new drawing is a mark. An input for a peg takes a picture as well, which has the pegs of everything in it, and has a list to choose one.
- **Several outputs:** a node lists named outputs next to its image. Wires name the output they come from.
- **Two kinds of wires:** the picture goes from `image` to `image`. Any other wire hands on a value and leaves the picture alone, so an arm can give its place to a sword and still be drawn itself.
- **CPU only:** these values are worked out once per frame, before drawing (section 4). Pixels can't drive them.
- **Other frames:** a node can ask for an input on any frame. A spring uses this to work out its movement from the first frame each time, so scrubbing and exporting give the same picture.
- **Missing values:** a setting falls back to its own value, and the status bar says why.

### Pegs

- A peg is a named point on a drawing, which its Drawing Pegs node places. Drawings on one layer use the same name for the same thing, so a peg belongs to a **layer and a name**, not to one drawing.
- A drawing without the peg keeps the place it had on the drawing before it, within the same block.
- Reading a peg gives its position, angle and scale as seen in the finished picture, after every deformer and transform. Pegs go along with the picture, so connecting one from any point on the way gives the place there.
- A drawing can be moved by its own peg. The peg is then read just before the node that uses it, so there is no loop.
- Nodes that follow a peg have a **rest frame**, on which everything stays where it was drawn.

## 7. Drawings and deformation

- **Cels:** a drawing holds many pictures, called cels. Each timeline block lists which cel shows on which frame. See `TIMELINE.md`.
- **Stroke and fill:** a typical drawing is a group with nodes that hold vector shapes. It is a group like any other, and the nodes also work without one. Both follow the block's cel list, so stroke and fill cels always have the same names. See "Filling" below.
- **One layer per drawing:** the stroke and fill are combined by a *flattened* composite, so a drawing has one z. This is a default of the group, not a limit of the contract.
- **Folds:** where a deformer folds one drawing over itself, the front part of the fold covers the back. If its input has several layers, the higher z wins instead. Flatten the composite before the deformer to make the fold decide. Drawings are flattened by default for this reason: otherwise the back part's outline would show through the front part's fill.
- **Rest poses:** each deformer block on the timeline has one rest pose. After a redraw, the animator starts a new block with a new deformer node.
- **Drawing through deformers:** strokes made on the deformed view are mapped back to the drawing under the rules in section 5.
- **Bake to drawing:** turns a deformed frame into an editable drawing. It needs `to_output` on every deformer in the chain.
- **Onion skins:** evaluate the graph at neighboring times, deformation included. Each layer's other frames are right behind it.
- **Sketches:** the strokes of a Brush that is marked as a sketch, on the same cels. Finished pictures never have them.
- **Known tradeoff:** deforming after the drawing also deforms line thickness. Baking could restore the original width.

### Filling

A fill cel holds two kinds of shape:

- **Boundary lines:** guides that are never rendered. Some are generated, some are drawn by hand.
- **Fills:** closed Bézier shapes with a color and optional masks.

The usual steps are:

1. **Generate lines.** Reads the connected stroke cel and creates boundary lines along the middle of its strokes.
2. **Close large gaps** by hand with a stroke tool.
3. **Fill.** The fill tool finds the region around the pointer, closes gaps up to a configurable size, and stores the result as a finished shape.

Fills do not change by themselves when the strokes change. The program marks the fill cel as possibly out of date. Generating lines again replaces only the generated lines; hand-drawn lines and fills are kept.

Neighboring fills must share exactly the same boundary curve, so no gap shows between them.

### Colors

- A color is saved as **a color picker and that picker's own values**, never as the color itself. It is worked out each time it is shown.
- Pickers are plugins, like nodes. The built-in ones are a hue and saturation wheel with sliders, a **color model** made of PNG pictures, and the project's named colors.
- A color from a color model is a place on a picture. Painting over the picture, in any program, changes everything that uses it.
- Named colors are in groups, and a color has the same ID in whichever group it is. Moving it never changes a drawing.
- A color whose picker or picture is missing shows in magenta, and keeps its values.

### Groups

A group shows several nodes as one in the graph view, with chosen sockets and parameters exposed.

- Groups organize the graph only. The compiler expands them, so a group changes nothing by itself. Putting rows together that had others between them can change their order.
- Layers in a group can still interleave with layers outside it, unless its composite is set to flattened.
- Tools act on a specific drawing node inside the group, never on the group as a whole.
- The composite is a node in the group. The group shows whatever is connected to its output, normally that composite.

### Presets

A preset is a group of nodes to start from. New drawings are made from the one called "Drawing", which can be changed. Using a preset makes a copy, so changing it later leaves earlier drawings alone. That is the difference from shared node groups (`DATA_MODEL.md`), which are linked.

## 8. Plugins

- A plugin has a manifest, shader code for `kernel()`, and CPU code for the rest. Nodes, with their tools, and color pickers use one registry. Panels and importers can later. The first version has a manifest and shaders, and no CPU code: see `PLUGINS.md`.
- The part of a node's ID before the dot is the ID of its plugin. `core` is the program itself.
- Node types have a permanent ID and version, such as `core.transform@1`, with rules for upgrading nodes of older versions.
- A missing plugin leaves a placeholder that keeps all parameters and connections.
- CPU code is proposed to run as sandboxed WebAssembly, so a crash can't take down the app and one build runs on every OS.
- GPU code can't be fully sandboxed. If a shader resets the graphics driver, the app must recover and disable the node responsible.
- **Test of the API:** if a built-in node needs private access, the plugin API is incomplete. The built-in nodes are in a crate that can only see that API, so this can't be overlooked.

## 9. Worked example: the reference shot

```
Shot composite --> Viewer
|-- Curve deformer
|   `-- Torso drawing               z 1
`-- Character (group)
    `-- Composite (pass-through)
        |-- Near arm drawing        z 2
        |-- Head and legs drawing   z 1
        `-- Far arm drawing         z 0
```

Inputs are shown indented under the node they feed. At equal z, the first input is in front, so the torso covers the head and legs where they overlap.

1. **Setup.** The arms, torso, and head and legs are separate drawings, each a stroke and fill group. The torso sits outside the character group. One torso drawing is held across the in-betweens while the others change.
2. **CPU phase.** The deformer evaluates its curve at the current time, using its block's rest pose.
3. **GPU phase.** Suppose the near arm is at z 2, the torso at 1 and the far arm at 0. Because the group is pass-through, the torso appears between the arms. If the near arm has a soft edge, the composite blends it, lowers the limit, and finds the torso next.
4. **Drawing on the torso.** Pen points go from the viewport through the composite's torso path and the deformer's `to_input`. Each `Point` is added to the stroke.
5. **Ambiguous spot.** If the deformer has folded there, it returns `Ambiguous`. The stroke ends at its last valid point and the image keeps rendering. The animator can bypass the deformer to draw there.
6. **Adding a mirror.** With a combining mirror after the deformer, tools can't reach the torso until the mirror is bypassed. Rendering and export still include it.

## 10. Open questions

1. **Depth search limit:** how many translucent layers one sample may pass through before the rest are ignored.
2. **Working color space:** which linear color primaries to use, and which display transforms to ship.
3. **Masks:** which shapes can mask a fill, and whether masks can come from another node.
4. **UI toolkit:** to be chosen with the UI design.
