# Graph Compiler

Status: draft 8, 2026-12-29. Companion to `DESIGN.md`. The first version is in `crates/studio-api`, `crates/studio-nodes` and `crates/studio-compiler`; `PLAN.md` lists what is missing. WGSL here is simplified.

## 1. Job

Turn a node graph into GPU work, so that:

- changing a value, a drawing, a z offset or the current frame never recompiles a shader;
- plugin nodes and built-in nodes are treated the same;
- an error is traced to the node that caused it.

## 2. Key idea: programs and layers

- A **program** is generated WGSL for one *chain structure*, such as "deformer, then drawing".
- A **layer** is data: which program to run, plus which parameters to give it.

The shader walks a list of layers from front to back and runs each one's program until the pixel is opaque. Two drawings with the same chain share one program, so adding another drawing usually adds only data.

## 3. Stages

1. **Expand groups.** Replace each group with its contents.
2. **Remove bypassed nodes** (editing view only).
3. **Evaluate on the CPU.** Choose the active block on each timeline layer, then resolve parameters, pegs, shapes, bounds and z ranges at the current time.
4. **Split into passes.** An input read by a neighborhood node such as blur is rendered to a texture first. Everything else stays in one pass.
5. **List the layers.** Walk back from the pass output. Pass-through composites disappear, and each input becomes one or more layers with its z offset added.
6. **Assign programs.** Look up each layer's chain structure in the cache; generate WGSL only for new ones.
7. **Sort and cull.** Order layers by z, then input order, which follows the timeline. A node without a row takes the place of the front thing that feeds it. Give each screen tile only the layers whose bounds touch it.
8. **Draw.** Run the passes, accumulating samples until the image is refined.

Stages 1, 2, 4 and 6 run when the graph's structure changes. The rest can run every frame. A deformer with no active block drops out of its chain, so the timeline is scanned ahead of time and every chain it uses is compiled before playback.

### What forces a recompile

| Change | Recompile? |
|---|---|
| Parameter, keyframe, peg or z offset | No |
| New stroke, or a different drawing on this frame | No |
| Another drawing with an existing chain structure | No |
| A chain structure not seen before | Yes, that program |
| Installing or editing a plugin | Yes, programs using it |

All programs in a pass live in one shader, so a new program also rebuilds that pass's pipeline. This happens on another thread while the viewer keeps the last good image (`Renderer::prepare`), because the graphics driver can take seconds. Three things keep it short: programs that the scene no longer uses are left out, the last 16 built shaders are kept so that undoing needs none, and a stroke being drawn uses the same programs as finished ones. Keeping built shaders on disk is planned.

## 4. Why distributing nodes over layers is safe

Stage 5 turns `transform(composite(a, b))` into `transform(a)` and `transform(b)`. That is only valid if the node treats each layer independently, which is the definition of **preserve**:

```
node(composite(a, b)) == composite(node(a), node(b))
```

Transforms and deformers can satisfy this. Two cases need care:

- **Group opacity** does not. Fading each layer separately lets back layers show through front ones. An opacity node must flatten.
- **Folds** follow the rule in `DESIGN.md`: across several layers, the higher z wins.

## 5. Depth

### Depth is an integer

z is a 32-bit integer, not a float. Going up through composites adds offsets, and passing `limit` down subtracts them. With floats the round trip can be off by one rounding step, so a layer is repeated or skipped.

A simulation of 20,000 random nested graphs compared the `limit` search with a direct sort:

| z type | Graphs with wrong layer order |
|---|---|
| 32-bit float | 10,624 |
| Integer | 0 |

Plugins that need fine depth can use a larger integer scale, for example 1024 steps per unit.

### Ties

A depth is `(z, order)`. Each composite gives its inputs separate order ranges, with the first input in front. It adds its range start on the way up and subtracts it (stopping at zero) on the way down, exactly like the z offset.

### Two ways to resolve depth

- **Layer list (normal case):** every layer has a constant z within a frame. The CPU sorts and the shader needs no `limit`.
- **Limit search:** used when a node declares a z that varies by position. Constant layers are still sorted; only varying nodes are searched.

## 6. Generated code

### What a plugin author writes

```wgsl
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let d = p - params.moved;
    let q = vec2f(dot(params.matrix.xy, d), dot(params.matrix.zw, d));
    return input_image(params.pivot + q, ctx);
}
```

`params`, `input_image`, `Ctx`, `shapes_color` (which draws a list of strokes or fills; `strokes_color` and `fills_color` draw only one kind, and make a much smaller shader), `number_at` and `point_at` (which read a list of numbers) and `random` are supplied by the compiler. In Rust, the node lists its parameters, works out their values for each frame, and states its role:

| Role | Meaning |
|---|---|
| Source | Has no input |
| PerLayer | Preserves depth: runs separately on each layer of its input |
| Retime | The same, but its input can be from another frame, which `input_frame(eval)` returns |
| Flatten | Takes its whole input as one layer |
| Composite | Puts its inputs on top of each other. They stay separate layers unless its `flatten` setting is on |
| Value | Makes no image and has no shader. It only has outputs for values |

A node can also list settings, each with a name and a default, and either a range or an on-off switch. The graph view shows them on the node.

### The API, and who can use it

| Crate | Contents | Can use |
|---|---|---|
| `studio-api` | What a node is: `NodeType`, `Description`, `Interact`, `Eval`, shapes, colors and helpers | The data model |
| `studio-nodes` | The nodes and color pickers that come with the program | Only `studio-api` |
| `studio-compiler` | The registry, and turning scenes into shaders | Both |

So a built-in node can't do anything that a plugin can't: it wouldn't compile. If a node needs more, `studio-api` has to offer it to everyone.

A node type has three parts:

- **`describe()`** returns a `Description`: everything that never changes, such as the name, the settings, the inputs, the tools and the shader. It is data, without any code in it. The registry asks once, and hands out a `NodeKind` with all of it.
- **`NodeType`** has what a picture needs: `evaluate`, `area`, `to_input`, `output` and so on.
- **`Interact`** has what the user does with the selected node: handles, tools, buttons, copying. `interact()` returns it, and a node without any of this leaves it out.

It is meant to grow without breaking nodes. Start a description with `Description::new`, and other results with `Default`. Kinds of things that a node receives, such as `Action` and `Done`, can become more, so a node ignores the ones that it doesn't know. `studio_api::VERSION` counts what was added.

To test a node alone, make an `Eval` with `Eval::new(&params, Host::default())` and change what matters in it. `displace.rs` has an example.

### Versions

Scenes save the version of each node. A node changes when its type has a new version without the old one, such as after a plugin was updated. `Description::upgrades` then says how, for each older version: `Rename`, `Scale`, `Default` and `Remove`. They reach settings, keyframes and wires. `Scene::with_catalog` applies them to a scene that was just read, `studio_model::upgrade` gives them as a change that can be undone, and presets are updated when they are used. While the old version is still there, nothing changes.

### Controls

What the user sees over the picture is part of the node type, so plugins have the same means as built-in nodes:

- **Settings** declare a control: a slider, a field, or none. A number can have keyframes, unless it is a count such as a number of rows. `Eval::number` returns the value on the current frame, so the node does nothing for it.
- **Lines and handles** come from `overlay(eval)`, at positions in the node's output. When a handle is dragged, `drag(eval, drag)` returns what to change. The program maps positions through the nodes that follow, draws everything, and adds keyframes to numbers that are animated.
- **Tools** are listed in `tools`, each with an icon made of lines, a letter, and settings of its own, such as a brush size. The program shows them, keeps their values, and passes on what the pen does, with its **pressure**. There are two ways to receive it:
  - `gesture(eval)` returns an object that gets every position from a press to a release, can show a preview, and makes one change at the end. Brushes and erasers work like this. The preview is asked for in every redraw, so a brush can go on while the pen is still. It can also change the node's settings, which is how the Displacement Brush shows its work.
  - `pointer(eval, pointer)` receives presses, drags, double presses, Enter and Esc one by one, and can change something each time.
- **Presets** are ready-made settings for tools, from `presets`, such as brushes. A tool with more settings than fit beside it lists them in `more`, under headings. The Brushes panel shows both, and gets its pictures from `sample(tool, values, ink, size)`. `Changes::settings` gives a tool new values, such as those picked up from a stroke. Settings in `keeps` belong to the hand, so presets leave them alone.
- A tool with `draws` can start a new drawing on an empty or held frame. One with `stays` remains picked when another node of the same type is selected. With `returns`, as erasers have, its letter goes back to the tool before when it is already used. `first_tool` starts one by itself. `Eval::tool` tells `evaluate` as well, so the node can show the drawing without the effect.
- **The [ and ] keys** go to `resize(tool, values, to)`, whatever tool is used. It returns new values for settings of the tools. With `None`, that is the `size` of the tool, or of the node's first tool with one. If there is nothing to change, the key goes to the drawing's node with brushes.
- **Fields** are buttons, names and notes that aren't settings, such as "Generate lines" or the names of pegs.
- **Lists** are settings with many numbers that a tool changes and that move together (`Setting::list`), such as the grid of the Displacement Brush. `Eval::list` returns the numbers on the current frame, and `Changes::list` changes them. One keyframe holds the whole list.
- **Jobs** are for work that takes a while. A field or tool returns `Changes::job`, the program does it in the background, and `done(eval, result)` turns the result into changes. Finding mouths for a voice is the only one so far.
- **Art:** a node with a drawing reads it with `Eval::art`, and changes it with `Changes::draw`. `Changes::new_layer` puts art on a new drawing on a layer of its own, as one step with the rest. It keeps its place in the picture, whatever comes after the old drawing.
- **Saved data** is anything a tool wants to keep, such as a drawn curve. `Changes::save` stores it with the node, and `Eval::value` reads it.
- **More numbers**, from `more_numbers(eval)`, are for a node with as many as the user makes, such as points. They can have keyframes like settings, and get one keyframe button together.
- **Starting values** can depend on the size of the page, such as a pivot in the middle, and on the frame.
- **Conditions:** `Section::matters` says when a heading with settings of a tool does anything, such as only for one kind of tip.
- **Following pegs:** `follows` puts the node in the menu of the picture, with a question for each peg that it needs.
- **Headings:** `group` is the heading in the lists of nodes to add. Any name works, so a plugin can make its own. `about` says what the node does in a sentence, for the Node Library.

- **Parts of a drawing:** a node with `in_drawing` has drawings, as Brush and Fill do. In the group of a drawing it has the same cels as the others, so the same timing. Anywhere else it uses the ones of the Brush that it gets its timing from. `Eval::art` finds the right art, also for a node that has its own. `goes` says where such a node goes in a drawing that it is added to, such as in front or at the back.
- **Strokes in another way:** a node with `shows_strokes` takes over the strokes that are connected to it, as Draw On does. The node they come from then shows only a stroke that is still being drawn.
- **Only for editing:** a node with `editor_only(params)` is left out unless the program calls `Compiler::set_editing`. Exports don't, so they can't include it by mistake.
- **View options:** `view_options` lists switches for the View menu, such as "Sketches". `Eval::shows` reads one. They belong to the user, not to the scene, and exports use the defaults.

- **What tools start with:** `tool_starting(colors, params)` gives the first settings of the tools, which can come from settings of the node. `Setting::swatch` and `Setting::preset` are made for that: a color and a brush that nothing can be connected to. `tool_defaults` names the settings that count. Nodes that have the same values there share the settings of their tools, and others have their own.
- **Several nodes of a type in a drawing:** `tool_key(params, tool)` can give the same tool another letter, depending on the node's settings, and `title(params)` another name. This is how S goes to a Brush that is a sketch, and B to the others.

The brush, eraser, peg, fill and line tools are part of the Brush, Drawing Pegs and Fill nodes, in `crates/studio-nodes/src/drawing`. The program itself only knows how to move the view.

### Values and pegs

`inputs` and `outputs` list sockets for values, and `output(eval, name)` works one out. In `Eval`, `number`, `point`, `color` and `peg` return what is connected, or the node's own value. `number_on` and `peg_on` do so on any frame of the scene, and `numbers_on`, `pegs_on` and `inputs_on` on many at once. Use those in a loop: each question costs something, above all for code that runs apart from the program. Values are only worked out when something asks, and are kept until the scene changes, together with any problems on the way. An output must give the type that the node lists for it: anything else counts as nothing, and is reported. `pegs.rs`, `path.rs` and `values.rs` have examples. A node in a drawing can also give only values, as Drawing Pegs does. Its output has the type `Pegs`, which only a setting for a peg and a composite take. The compiler finds the place of the one that is chosen itself, so such a node has nothing to work out.

### The catalog

The commands that change a scene are in `studio-model`, which doesn't know the node types. They get what they need from `Registry::catalog()`: the inputs and outputs of each type, whether it makes a picture, whether it belongs in drawings and where, and how older versions are updated. The program hands it over with `Editor::set_catalog`. So a plugin gets the same wires as a node that comes with the program, and never needs its ID in a list there.

- A wire must fit: `connect_value` refuses an input or an output that a node doesn't have, and types that don't go together.
- A node whose type isn't installed keeps its wires, but gets no new ones.
- Bad wires in a file are kept as well, and reported when a frame is compiled.
- Without a catalog, as in a program that only reads scenes, nothing is checked.
- `Registry::newest` is for new nodes, and `Registry::get` for those of a scene, which save their version.
- `Compiler::set_registry` changes the types while a scene is open. Set the editor's catalog again as well.

### Color pickers

A picker (`ColorPicker` in `color.rs`) turns its saved values into a color, and describes its panel as a list of widgets: pictures to click on, sliders, choices, swatches, and the project's named colors. It never draws anything itself, so it doesn't depend on the interface toolkit. `pickers.rs` has three.

A value for the shader can also be a **list of numbers** (`GpuType::Numbers`), worked out on the CPU for each frame. It goes into the parameters buffer after the node's own values. This is how a curve or a mesh reaches the shader.

`crates/studio-nodes/src/effects` has four examples that use nothing but this interface: `boil.rs` is the shortest, `curve.rs` and `mesh.rs` use all of it.

### A second picture

A node with an input called `matte` of the type `Image` can read a second picture with `matte_image(point, ctx)`. It arrives as one layer, and is empty if nothing is connected (`Eval::is_connected` tells). In the compiled chain it is a second function call, whose slots come after those of the input. The area passed to `area()` includes both. Tools find their way from the second picture as well, so its drawing can be edited although it only shows as a hole.

### Helpers for shaders

Besides `random` and the lists, there are `to_display` and `from_display` between linear light and what a screen gets, `luminance`, `noise_at`, which is smooth, and `random_at`, which gives two numbers to each cell of a pattern. Changes such as contrast look even to the eye on display values.

`Simple` in `studio-api` makes a node from only its settings and its shader. Every setting is a parameter with the same name. Most nodes in `color.rs` and `filter.rs` are a few lines each. `Warp` does the same for nodes that show each point somewhere else, with the formula once for the shader and once for tools. A test in `studio-render/tests/warps.rs` compares the two at every pixel, so add new ones there.

### Pictures from files

A node asks for a file, one of a sequence, or a frame of a video with `Eval::picture`, and passes the result on as a value of the type `GpuType::Picture`. The shader reads it with `picture_at(params.picture, pixel, blend)`, where `pixel` counts from the top left corner of the picture. `pictures.rs` has the three nodes that do this.

- The compiler doesn't read files. `Compiler::set_media` gives it something that does: `studio_media::Library`. In the editor, what isn't read yet comes back as waiting, and the frame is compiled again once it is there. For finished pictures, `Library::waiting` waits for every file.
- A file that can't be found or read gives a picture that says so, and a problem on the frame.
- **Asking for files:** a field returns `Job::Files`, the program shows the dialog and copies what was picked, and `done` gets `Done::Files`. A node that lists the kinds of files it shows in `files` also gets the switch to refer to files instead, and importing such a file uses the first node that isn't in a drawing and lists its kind.
- `Changes::pictures` puts files on this frame and the ones after it, `Changes::length` changes the block, and `Changes::from` its offset, which is `Eval::from`.

### Choosing drawings

A value of the type `Timing` decides which cel of a drawing shows. The node saves a list called `timing`, and every part of the program reads that directly (`DATA_MODEL.md`), without asking the node. `lipsync.rs` is the example. The Brush node only passes the timing on. A drawing gives it as well, on a wire that starts at its group.

An input of the type `Marks` is for nodes that do something at certain moments. It takes a timing, or marks that have no drawings, as Timing Marks gives them. `Eval::changes(name, after, until)` lists the frames where there is a new drawing or mark. A `Transformation` is a movement with a turn, a size and a pivot, which `Eval::transformation_on` reads. A peg isn't one, because it is a place. `moving.rs` uses all of these.

**Authors don't handle depth.** Every node so far has a constant z, so the compiler takes care of it. Nodes whose z varies by position will get a second form of `sample` with the `limit` argument.

### Tools

A node can also say where a point in its output comes from (`to_input` in Rust), following `DESIGN.md`, section 5. The compiler finds the route from a drawing to the output, and tools map points back along it. A node that doesn't answer blocks tools, and is named in the message. `to_output` does the opposite, for showing guides and handles in the right place.

A stroke being drawn is compiled as its own small list of shapes in front of the cel's strokes, so a detailed cel isn't converted again for every pen movement. The shader goes through a drawing's lists front to back, so this needs no program of its own.

### What the compiler does with it

- **Passes on `ctx`.** A node can change a copy of it for its input. Line boil adds to `ctx.grain`, which moves the texture of brushes in every stroke behind it.
- **Renames** every module-level name to include the node's ID and version, because WGSL has no namespaces.
- **Replaces `input_image`** with a direct call to the next node in the chain.
- **Asks each node for its area**, so tiles can skip its layers. A node that doesn't say is drawn everywhere, which is correct but slower.
- **Generates the parameter loader** from the declared parameters.
- **Checks each kernel** when it is added, for common mistakes. For a plugin, `Registry::shader` gives the whole shader with only one of its nodes, and `studio-plugins` validates that before anything uses it.

Renaming works on tokens. Every use of a name defined by the plugin changes together, including any local variable that shares it, so the meaning stays the same. Struct members are recognised by position and left alone.

### Main loop

```wgsl
for (var i = tiles[t]; i < tiles[t + 1] && acc.a < 0.9999; i++) {
    let layer = layers[tiles[i]];
    var c = vec4f(0.0);
    switch layer.program {
        case 0u: { c = prog0(layer.slots, p, ctx); }
        case 1u: { c = prog1(layer.slots, p, ctx); }
        default: {}
    }
    acc = over(acc, c);
}
```

### Data layout

| Buffer | Contents |
|---|---|
| Layers | Program number, first slot, and for other frames in the onion skin their color and opacity, sorted front to back |
| Slots | For each node in a layer, where its parameters start |
| Parameters | All node parameters, packed together, with the lists of numbers they point to |
| Shapes | Color, kind and first curve of each stroke or fill, how many curves it has, and the width of a pencil stroke |
| Curves | Quadratic Béziers for all visible shapes, and after those of a stroke with a brush what the brush needs |
| Tiles | For each tile, where its list of layers starts, then all the lists |
| Grids | For each drawing, the curves near each cell |
| Pictures | A texture with pieces of 256 x 256 pixels. Where each piece of a picture is comes after the other parameters |

A few large shared buffers are used because WebGPU limits how many a shader can bind. With the output, all 8 that every GPU supports are now in use. If another is needed, slots can move into the parameters buffer.

### Held pictures and the onion skin

A node of the role Retime asks for its input on another frame. Hold is one, and a plugin can be, too. Everything before it is walked on that frame, and nothing there can tell. In the shader, the node passes on a `ctx` whose `time` is that frame, so that noise stands still as well.

Tools need the same frames the other way round:

- `Compiler::shown_frame(scene, id, frame)` is the frame that something is asked for while the scene shows `frame`. It follows the wires to the output, and then applies each Retime node on the way back. Cels, keyframes and values go by this one.
- `Compiler::route` takes the frame of the scene. Each node on the way has the values of the frame that it is asked for, which can differ between them.
- `Compiler::pictures` says on which frames something gets another picture. The onion skin counts with it.

`Frame::is_same_picture` tells whether a frame has to be drawn again. A frame whose shaders use the time (`Frame::moves`) always has to.

For the onion skin, the scene is walked again for each other frame, with only the drawings on layers that are included. The results go behind the current ones of the same layer. Anything that would draw exactly the same is left out.

### Curve grids

Each drawing's strokes and fills have their own grid, in the drawing's own space, so transforms and deformers don't affect it. It is built once per cel and reused until the cel changes.

- A cell lists the strokes and fills that can cover it, front to back, and the curves of each that touch the cell.
- A fill also depends on curves further right, because the inside test counts every curve a ray crosses. Each cell stores that count, so a cell deep inside a fill needs no curves at all.
- Cells start small and are made larger when wide strokes or large fills would make the grid too big.

The format is described in `grid.rs`.

### Brushes

A stroke with a `brush` is a kind of shape of its own. `ink.rs` turns the settings into rows beside its curves, whenever the drawing changes:

- **A line** has the curves of the stroke. A flat nib is a round one in a space that is stretched, so the search for the nearest place stays the same. How far along the stroke a curve is, its opacity and the pressure come in a second row for each curve.
- **Stamps** have one curve each, which is only a place and a size, so the grid finds them like any other. The second row turns a point into the stamp's own space. The outline of the stamp is there once for the whole stroke, and tested like a fill.

Edges, bristles and grain are formulas in `studio_brush_color`. The same calculation is in `ink::color_at` for small pictures, and a test compares the two for every brush. Change both together.

Graphics drivers copy such functions into every program that uses them, so their length counts many times when a shader is built. Noise, grain and bristles are therefore worked out in as few places as possible, and a node that has no strokes doesn't include them.

### Keeping drawings on the GPU

Curves and grids don't belong to a frame. The compiler keeps one store of every drawing used lately, and data is only added at the end, so each drawing is uploaded once and then reused by every frame that shows it. When too much is unused, or the store passes 120 MB, it starts again as a new *generation*. A frame records its generation, and the renderer refuses a frame from an older one.

## 7. The reference shot, compiled

Each drawing is a group of a Brush node, a Fill node and others that draw nothing here, joined by a flattened composite (see `DESIGN.md`, section 7).

**Programs**

| Program | Chain |
|---|---|
| 0 | stroke over fill |
| 1 | curve deformer, then stroke over fill |

**Layers, front to back**

| Layer | z | Program |
|---|---|---|
| Near arm | 2 | 0 |
| Torso | 1 | 1 |
| Head and legs | 1 | 0 |
| Far arm | 0 | 0 |

Torso and head tie at z 1; the torso is in front because it is the earlier input of the shot composite.

Two programs cover the whole shot. The arms and head change on every frame, and that only changes which curves their slots point to.

### Test result

A hand-written version of this output, with a simple bend in place of the curve deformer and boxes for shapes, compiled and ran in Chrome's software WebGPU. All six points checked had the expected color:

| Point | Linear RGBA |
|---|---|
| Translucent near arm over the torso (far arm correctly hidden) | 0.5, 0.5, 0, 1 |
| Far arm painted HDR blue | 0, 0, 4, 1 |

The other four were the near arm alone, torso, head and empty space. This checks correctness, not speed, and not through wgpu itself.

### Tests of the real compiler

The generated shader was run in Chrome's software WebGPU on random strokes and fills, including loops, cusps, dots and very wide lines. Each sample was compared with a separate brute-force calculation. Of nearly 2 million samples, 68 differed, all within 0.04 scene units of an edge.

### Tests of the wgpu renderer

- Distinct frames of the walking demo, drawn by `studio-render`, were compared with the browser preview at 1280 x 720 and 8 samples. The two use different shader compilers and different software drivers. Every pixel was identical.
- After curve grids were added, 40 random scenes of strokes and fills matched the earlier renderer in all 6.9 million pixels. A test also compares grid lookups with testing every curve.
- Random scenes with nested transforms are drawn with four tile sizes, and with samples added in several passes. The images must be identical to the last bit.

## 8. Failures

- **Kernel fails validation:** the node renders as empty with an error badge; other layers still draw.
- **Runaway shader:** work is submitted in small groups of tiles to stay under driver time limits. If the GPU device is still lost, rebuild it and disable the plugin that changed most recently.
- **Too large a graph:** split the pass at a composite, using textures between parts.

## 9. Open questions

1. **Cost of `switch`:** neighboring samples running different programs can slow a GPU down. Measure on real shots before optimizing.
2. **Folding deformers in a chain:** each one can double the samples of everything before it. Decide on a limit or warning.
3. **Depth search limit:** how many translucent layers a varying-z node may be searched for.
