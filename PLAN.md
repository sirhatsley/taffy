# Taffy: First Version Plan

Status: 2026-12-29. The goal is one thin path through the whole program: **draw a stroke, fill it, place it on the timeline, play it back, save and reopen it.**

## Steps

| Step | Result | Status |
|---|---|---|
| 1. Data model | Projects, scenes, undo, saving, command-line tool | **Done** |
| 2. Graph compiler | Turns a scene into WGSL and buffers, with a browser preview | **Done** |
| 3. Renderer | Runs the compiled scene with wgpu, first to an image file | **Done** |
| 4. Window | Viewport, timeline, playback | **Done**; runs at 24 fps on Windows |
| 5. Drawing | Pen input, strokes, eraser, undo and saving in the UI | **Done**; tried with a Huion tablet on Windows |
| 6. Filling | Generate lines, close gaps, fill | **Done** |
| 7. Graph view | See, connect, group, move and organize nodes | **Done** |
| 8. Timeline and animation | Editing blocks and rows, effects on layers, keyframes, controls over the picture | **Built**; to be tried. See "Timeline" |
| 9. First effects | Curve deform, mesh warp, line boil, fast blur, and the node API they need | **Built**; to be tried. See "Effects" |
| 10. Node API and more nodes | Tools, values, pegs, color pickers and presets in the API, and nodes that use them | **Built**; to be tried. See "Tools", "Pegs", "Colors" and "Presets" |
| 11. Sketches, onion skin, frame rates | Rough drawing that never renders, other frames behind the drawings, and animating on twos, threes and so on | **Built**; to be tried. See the sections with these names |

| 12. Scenes, sound, rendering | Several scenes in a project, sounds on layers, and videos or pictures from the program | **Built**; to be tried, sound above all. See "Scenes", "Sound" and "Rendering" |
| 13. Placing nodes | Nodes from the graph as blocks, and effects that are always active | **Built**; to be tried. See "Timeline" |
| 14. Displacement, lip-sync, colors | Brushes that push the picture around, types of keyframes, mouths from a sound, cutting, and nodes for colors and light | **Built**; to be tried. See "Keyframes", "Displacement Brush", "Lip-sync" and `NODES.md` |
| 15. Draw On, transform and distort nodes | Strokes that draw themselves, and fourteen nodes in all | **Built**; to be tried. See "Draw On" and `NODES.md` |
| 16. Keyframe rows | Keyframes of nodes inside drawings and in the graph on the timeline, and right clicks that never drag | **Built**; to be tried. See "Timeline" |
| 17. Nodes apart from layers | Every node in the graph under its own name, with its own wires, also if it shares a layer | **Built**; to be tried. See "Graph" and `TIMELINE.md`, section 3 |
| 18. Color, Matte and Generate nodes | Patterns, shapes and light from nothing, more ways to change colors, and nodes for where a picture shows | **Built**; to be tried. See `NODES.md` |
| 19. Movable panels and workspaces | Panels that can be docked anywhere, share tabs or float, and named workspaces. A Color panel, and color models that zoom | **Built**; to be tried. See "Panels and workspaces" and "Colors" |

Left out of the first version: installing external plugins. The built-in stroke, fill and composite nodes will still use the public node API, so it gets tested early.

## Code layout

| Crate | Contents | Depends on |
|---|---|---|
| `studio-model` | Scenes, edits, undo, files | Nothing |
| `studio-compiler` | Graph to WGSL and GPU data, and the node API | `studio-model` |
| `studio-render` | GPU work, and saving images | compiler, wgpu, png |
| `studio-sound` | Reading and mixing sound files | model, symphonia |
| `studio-export` | Pictures and videos of whole scenes | all of the above, jpeg-encoder |
| `studio-cli` | The `taffy-cli` command | all of the above |
| `studio-app` | The desktop program, `taffy` | all of the above, egui, cpal |

On Linux, `studio-app` needs the ALSA development files to build (`libasound2-dev`). Windows and macOS need nothing more.

## Trying it

Install Rust 1.95 or newer from https://rustup.rs, then run this in the project folder:

```
cargo test
cargo run -p studio-cli -- demo my-demo
cargo run -p studio-cli -- show my-demo
cargo run -p studio-cli -- check my-demo
cargo run --release -p studio-app -- my-demo
cargo run -p studio-cli -- render my-demo 5 frame5.png
cargo run -p studio-cli -- preview my-demo preview.html
cargo run --release -p studio-render --example speed
```

`studio-app` opens Taffy. The built programs are `taffy` and `taffy-cli`; the crates keep their `studio` names. `demo` makes the running girl from the pictures in the README, and `demo my-demo walk` makes a plain walking figure, which is smaller and quicker to draw. `render` draws one frame on the graphics card. `preview.html` plays the scene in Chrome or Edge, which is useful for sharing. `speed` times the renderer.

| In the program | Does |
|---|---|
| Space | Play or pause. Hold it and drag to move the view with any tool |
| Left, Right | Previous or next frame |
| Home, End | First or last frame |
| Drag on the ruler | Scrub |
| B, E, P | Brush, eraser and peg, which belong to the Stroke node. E again goes back to the tool before, so a pen button set to E switches between the two |
| [, ] | Smaller or larger brush or eraser. With a tool that has no size, this changes the Brush |
| G, L | Fill, and lines that close gaps, which belong to the Fill node. Shift+click removes a fill |
| H | Move the view |
| Right click on the picture, or the side button of a pen. It can slip or take long; the menu opens where you pressed | Select another node, cut and paste, or follow a peg |
| Ctrl+C, Ctrl+X, Ctrl+V on the picture | Copy, cut or paste what the selected node holds |
| Space+drag, middle drag, wheel | Move or zoom the view with any tool |
| F | Fit the page |
| N | New drawing on this frame |
| Click a layer | Choose what to draw on |
| I | Add a keyframe to the selected effect |
| Ctrl+Z, Ctrl+Shift+Z, Ctrl+S | Undo, redo, save |
| Wheel, Shift+wheel, Ctrl+wheel on the timeline | Scroll, scroll sideways, zoom |
| Click the triangle by a group's name | Show or hide its rows |
| Shift+F3 | Show or hide the graph. Its own keys are under "Graph view" |

The tests in `studio-render` need a graphics driver.

## Panels and workspaces

| To do this | Do this |
|---|---|
| Move a panel | Drag its tab. A pink area shows where it will go: beside another panel, along a whole side of the window, or among another panel's tabs |
| Move all panels that share tabs | Drag the empty part of the bar beside the tabs |
| Let a panel float | Drop it on the middle of the picture, or hold Ctrl while dropping it anywhere. Right-clicking its tab does it too |
| Dock a floating panel | Drag its tab, or right-click it |
| Move the tools or the playback bar | Drag the dots at its left end. Bars only go above or below something |
| Resize | Drag the line between two panels, or the edges of a floating one |
| Close, and open again | The cross on the tab, and the Window menu. A panel comes back where it was, unless other things have moved |
| Stop a drag | Escape |

The picture always shows, and everything else is arranged around it. Floating panels stay inside the window.

**Workspaces** are arrangements with a name. The list is at the right end of the menu bar, and in the Window menu. Animation, Drawing and Nodes are always there. Changes stay with a workspace, also after closing the program, until "Reset to saved layout". "Save as new workspace" keeps your own, which can be saved over, renamed and deleted. They belong to the program and not to a project.

In the code, `workspace.rs` has the places of the panels and `dock.rs` shows and moves them.

## Tools

Tools belong to the selected node, and the bar at the top shows them with their settings. Clicking a drawing on the timeline selects its Stroke node. The letter of a tool of the Fill node selects that node, and the other way round.

**Right-clicking the picture** opens two lists. On the right are commands. On the left are the nodes beside the selected one, such as Stroke and Fill, and below them what is one level up, such as other layers in the group. Typing searches both.

## Pegs

1. Select a drawing, press P, and click to place a peg. Drag it to move it. Its name is in the bar at the top.
2. On the layer's other drawings, the first click places the same peg again.
3. Go to a frame where another layer is in the right place, select that layer, right-click the picture and choose one of these:

| Command | Node | Does |
|---|---|---|
| Follow a peg | Follow peg | Moves, turns and scales with it |
| Follow a peg on a spring | Spring constraint | The same, but late, too far, and then settling. **Tension** is how hard it pulls, **Inertia** how much speed it keeps |
| Stretch between two pegs | Two-point constraint | Keeps both ends on their peg. **Volume** makes it thinner as it gets longer |

"Rest frame" is the frame on which everything stays where it was drawn. The constraints are modeled on the ones in Toon Boom Harmony. **Get Peg** gives a peg's place to any other node, as a point or as numbers.

## Colors

Click a color to open its picker. For a color model, choose "Color model", add PNG files, and click on the picture. The files are copied to `color-models` in the project folder. After a change in a paint program, everything that uses them follows within about a second.

- **Zoom** into a color model with the wheel or the buttons below it, and **move** it with Space+drag or the middle button. "Fit" shows all of it again.
- **The Color panel** (Window > Color) shows the same as the color button of the tool in use, and stays open. A picture in it is as large as the panel. With a tool that has no color, it shows the brush's.

## Presets

Right-click a group or a drawing in the graph and choose "Save as preset". Presets are in the lists of things to add. View > Node presets lists them all, to change, rename or delete them. Saving one as "Drawing" changes what all new drawings are made of. Presets are stored per project, by decision, so that a project stays portable.

## Sketches

Press **S** on a layer with drawings to sketch on it. The first time, this adds a **Sketch** node to every drawing on the layer, including ones made later. Right-clicking the layer's name adds or removes it too.

- The pencil has one width. Pressure changes its opacity, up to the Opacity slider, and Lightest is the opacity of the lightest touch. Its eraser only erases sketch lines.
- The sketch is part of the drawing, so it has the timing of the strokes. It shows under the strokes and over the fills.
- It only shows in the editor. `render` and `preview` always leave it out.
- View > Sketches shows or hides all of them. This switch comes from the node type, so plugins can add their own there.

## Onion skin

Modeled on OpenToonz. The button beside the frame rate, or O, turns it on.

- **Markers** above the frame numbers say which frames show. Click for one that keeps its distance from the current frame, and Shift+click for one that stays on that frame. Right-click for more. Fixed markers last until the project is closed.
- **All layers / This layer** switches between everything and the selected layer or group.
- **The button on each layer** includes it, or leaves it out. This is saved in the scene.
- The "..." menu has the number of frames, the colors and the opacity.
- Each layer's other frames are right behind it, deformed as they are on their frame. A drawing that hasn't changed isn't shown twice. Playing hides the onion skin.

## Frame rates

Turn on the **Frame rate** row with the Show button above the layer names, or by right-clicking the frame numbers. Click a frame on that row to choose ones, twos, threes, fours or any other number from there on, and drag a flag to move it.

- The whole picture holds, including effects and springs, and the same in `render`. The project's own rate, such as 24 fps, stays.
- On a held frame, tools and new drawings work on the picture that shows. On twos, drawing on frame 6 can change frame 5.
- Onion skin markers count pictures, so "2 before" is four frames on twos.
- Sound isn't affected.

## Scenes

The menu with the scene's name, beside View, lists the scenes of the project. It also adds, duplicates, renames, reorders and deletes them. Each scene keeps its undo steps and unsaved changes while another one shows, and saving writes them all. Deleting takes a scene out of the project, but leaves its files in `scenes`.

## Sound

- **Import** WAV, MP3, Ogg Vorbis, FLAC, AAC or AIFF files with File > Import sound, from the timeline's right-click menu or Shift+A, or by dropping them on the window. They are copied to `sounds` in the project folder.
- **Any layer** can have sounds, also beside drawings or effects, where they get the lower part of the row. Two sounds can't overlap on one layer, so a second one gets a layer of its own.
- Drag a sound to move it, drag its ends to trim it, and right-click it for its volume. Hiding a layer with M silences it while editing.
- **Scrub sound**, below the picture, plays a short piece whenever the current frame changes. Playback itself always has sound.

## Rendering

File > Render, or Ctrl+M, writes one scene or all of them in order, and goes on in the background.

| As | Needs | Good for |
|---|---|---|
| MP4 | [ffmpeg](https://ffmpeg.org), installed or beside the program | Sharing |
| AVI (Motion JPEG) | Nothing | Other video programs. At most 4 GB |
| PNG pictures | Nothing | Compositing, also with a transparent background. Sound goes into a WAV file |

Pictures never replace files that are there. A video only appears under its name when it is complete. Sketches, the onion skin and bypassing have no effect here. `taffy-cli movie` does the same from the command line.

## Pen pressure

On Windows, pressure arrives through Windows Ink. For a Huion tablet, turn on "Enable Windows Ink" in the Huion driver, then restart the program. The top right of the window shows the pressure as it arrives. Tablets set to WinTab still draw, but at full width. WinTab, and pressure on macOS and Linux, have not been looked at yet.

## Filling

- The first fill on a drawing generates boundary lines along the middle of its strokes. "Generate lines" does it again, and turns orange when the strokes have changed since.
- While the Fill node is selected, generated lines show in blue, lines drawn by hand in orange, and gaps that will be closed in green.
- A gap is measured between the edges of the strokes, in scene units.
- Areas are found from where the curves cross, not from pixels. A fill's outline is made of pieces of the boundary lines, so neighbouring fills share the same curves. The method is described in `studio-compiler/src/drawing/region.rs`.
- Each loose end closes at most one gap. Lines that lie exactly on top of each other for a stretch may confuse it.
- A click takes about 0.1 seconds on a drawing of 300 strokes.

## Speed

Measured on 2026-12-28 on an NVIDIA Turing card, in the desktop app's browser: 1920 x 1080, 4 samples per pixel, GPU time only. Playback at 24 frames per second allows about 42 ms.

| Scene | Neither | Tiles only | Tiles and curve grids |
|---|---|---|---|
| 100 small drawings, 10 strokes each | 87 ms | 3.4 ms | 1.4 ms |
| 10 large drawings, 100 strokes each | 105 ms | 71 ms | 9.6 ms |
| 20 full-screen drawings, 300 strokes each | 971 ms | 971 ms | 19 ms |

Tiles (32 pixels) skip whole drawings; a grid inside each drawing finds the curves near a sample. Neither changes a pixel. A grid is built when a drawing changes, which takes roughly 10 ms for 300 long strokes (about 30,000 curves), and is then reused.

## Look

`crates/studio-app/src/theme.rs` has every color, font and icon of the interface, and the parts that all panels share. The brand colors are in `brand.rs`, and the interface is made from them: panels are Licorice, text is Wax paper, and Strawberry pink always means "chosen" or the main button. The playhead is Wax paper. On Windows, the menu bar is also the title bar (`window.rs`). Drawings are blue, effects purple, groups green and sounds teal, in the timeline as in the graph. The letters are [Inter](https://rsms.me/inter/), which is included under the SIL Open Font License.

## UI toolkit

**egui** was chosen for the first version. It draws through wgpu, so the viewport and the interface can share one GPU device, and custom-drawn areas such as a timeline are straightforward.

| Option | For | Against |
|---|---|---|
| egui | Quickest route to custom editors; works directly with wgpu | Plainer look; large interfaces need care to stay organized |
| Iced | Clear structure for a large program; also uses wgpu | More work for custom, drag-heavy views |
| Slint | Polished, with its own design language | Embedding our own viewport takes more work; check its license terms |

Because all editing goes through `studio-model`, changing toolkit later would not affect projects, undo or rendering. Its window library (winit) passes on pen pressure on Windows; macOS and Linux still need checking.

## Timeline

These keys work while the pointer is over the timeline:

| On the timeline | Does |
|---|---|
| Shift+A, or right-click an empty place | Add a drawing, an effect, a layer, a group or a sound. A drawing or an effect goes on the selected layer if there is room and it holds the same kind, and otherwise gets a new layer in front. A right click adds at the frame that was clicked |
| Shift+P, or "Place node" | Put a block on this frame with something that exists: an effect that is only in the graph, or a drawing or effect that has blocks already. It always goes on the layer it is on, since nothing can be on two |
| Drag a block | Move it, also to another layer. With Ctrl, copy it |
| Drag its start or end | Trim it, or hold it for longer |
| Drag the line between two drawings | Change when the second one starts |
| Drag on an empty place, or Shift+drag anywhere | Select with a box |
| X or Delete | Delete the selected blocks or keyframes. After clicking a name, delete that layer or group |
| Shift+D | Duplicate, then click to place |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste blocks or keyframes at the current frame. Keyframes go back to their own node, or to another one of the same type if you select that or its layer |
| Drag a name | Reorder rows, or move them into and out of groups |
| Double-click a name, or F2 | Rename |
| Right click | New layer, loop, make unique, remove a drawing, add keyframes, and the type of a keyframe. Below the names, it adds a layer at the front |

**Keyframe rows.** Nodes without a block have a row for their keyframes, as soon as they have any: nodes inside drawings, such as Draw On, under their layer, and effects that are only in the graph below the rows of their group. Keyframes there are edited like all others, and a click on the name selects the node. If a layer has several drawings with the same type of node, they share a row. The triangle on the layer hides them, and "Show" → "Keyframes of other nodes" hides all of them. Trimming the start of a drawing leaves its keyframes on the same frames of the scene.

**Always active.** An effect with this switch also works on frames without a block, going on from the block before. Effects made in the graph have it on, and effects made on the timeline have it off. The switch is on the node and in the block's right-click menu, and a thin line on the timeline shows it. Deleting the last block of such an effect puts it back into the graph alone. Drawings don't have this: they only show in their blocks.

**Keyframes.** Any number on any effect can have them. The diamond beside a setting adds or removes one; I does it for the whole effect. Once a setting is animated, changing it on another frame adds a keyframe there. Keyframes count from the start of the block, so they move with it.

Each keyframe has a type, which says how the value goes on from there. Right-click a keyframe to change it: on the timeline, in the panel over the picture, or on the node. A new keyframe gets the type of the one before.

| Type | Shape | The value |
|---|---|---|
| Smooth | Round | Goes to the next keyframe gently, and never past either value |
| Sharp | Diamond | Goes there in a straight line |
| Hold | Square | Stays until the next keyframe |

Expressions are meant to become another type later.

**Controls over the picture** show for the selected effect while it is active. They come from the node type (`COMPILER.md`, section 6), so effects in plugins get them too.

## Effects

| Effect | What it does | How to start |
|---|---|---|
| Curve deform | Bends a drawing along a curve | Click along the part to bend, then double-click or press Enter. After that, drag the points |
| Mesh warp | Warps a drawing with a grid of points | Drag a frame around the part to warp, then drag the points. With Shift, nearby points come along |
| Line boil | Moves lines a little, differently every few frames | Open the drawing in the graph (double-click it), add the effect, and drop it on the wire from Stroke. The fills then stay still |
| Fast blur | Softens its input | Set the radius |
| Displacement Brush | Pushes a drawing around with brushes | Paint on the picture. See below |

`NODES.md` lists all the others, and what could be added.

**Setting up and animating are separate.** "Draw curve" and "Place mesh" define the starting shape, and doing it again removes the old animation. "Adjust curve" and "Adjust frame" show the drawing without the effect, to correct the starting shape. Everything else moves the points, which can have keyframes: I, or the diamond beside "Points", adds one for all of them.

**While an effect is selected**, clicks don't draw. Click a layer on the timeline, or right-click the picture, to draw again.

**Limits**

- The blur averages random points nearby, so it has a little grain while playing and gets smooth when standing still. More quality means less grain, and takes longer.
- Where a mesh folds over itself, the part that moved the furthest is in front.
- Changing the number of columns or rows of a mesh keeps the positions by column and row, so set it before warping.
- Tools treat a boil or a blur as if it weren't there, so new strokes land where they are drawn, apart from the wobble.

Time for one 1920 x 1080 frame at 4 samples, compared with the same 500 x 500 square without an effect, measured with a software renderer: boil 1.0, mesh 1.7 to 2.5, curve 3.8, blur 3.8. A graphics card is much faster, but the proportions should be similar.

## Displacement Brush

Like "Liquify" in photo editors. Select the node and paint; the picture follows the brush. Any effect or drawing can be its input, and several layers if it comes after a composite.

| Tool | Does | With Shift |
|---|---|---|
| Push | Moves the picture along with the brush | |
| Push left | Moves it to the left of the stroke | To the right |
| Twirl | Turns it clockwise, also while the pen stays in place | The other way |
| Pinch, Punch | Pulls it together, or makes it grow | The other one |
| Turbulence | Stirs it | |
| Restore | Takes changes back bit by bit | |
| Freeze, Thaw | Protects an area from the other brushes, and frees it again. Lines show what is frozen | |

**Size**, **Hardness** and **Strength** are shared by all of them, and pressing harder does more.

**Animating it.** Everything the brushes did is one setting, "Displacement". Click its diamond to add the first keyframe. After that, painting on another frame adds one there, and the picture flows from one to the next according to their types. "Amount" can be animated by itself, also past 100%. "Restore all" makes the current frame flat.

The displacement is a grid with 128 squares across the longer side of the page, so a brush smaller than about two of them has little effect. View > Displacement grid shows it.

## Lip-sync

A Lip-Sync node listens to a layer with a voice, and chooses the drawing on every frame. It uses [Rhubarb Lip Sync](https://github.com/DanielSWolf/rhubarb-lip-sync), a free program that isn't included. Unpack it beside this program, or pick the file when asked. That is remembered.

1. Import the voice on any layer.
2. Select the layer for the mouth, which needs a drawing, and add **Lip-Sync** with Shift+A over the timeline. It goes into the drawing, connected to the Timing of its Stroke node.
3. Pick the layer under "Sound", and press **Listen**. The first time, the block gets as long as the speech.
4. Go to a frame with a mouth that is still yellow on the timeline, press N, and draw it. It then shows wherever that mouth comes up.

The mouths have Rhubarb's names. A is closed, B slightly open with the teeth together, C open, D wide open, E slightly rounded, F puckered, G the teeth on the lip, H a raised tongue, and X at rest. With "A to F", the last three aren't used.

- **Words** makes the result more exact, if you have what is said written down. **Voice** has a choice for languages other than English.
- **Shortest** keeps mouths from flickering.
- **Earlier** and **Later** move all of them by a frame.
- "Listen again" turns yellow when the sound or a setting has changed. The mouths stay as they are until you press it.
- As long as something controls the timing, drawings can't be placed in the block by hand. Remove the wire to do that again.

## Draw On

Shows the strokes of a drawing as if they were being drawn. Select the layer and add **Draw On** with Shift+A over the timeline, or turn on "Draw On on this layer" in the right-click menu of its name. Then animate **End** from 0 to 100.

- The strokes come in the order in which they were drawn, each from its first point to its last. **Order** can start them all together, and **Reverse** goes from the end to the beginning.
- Animating **Start** as well takes the lines away from their beginning. With both a little apart, a short piece travels along the path.
- **Taper** thins the tip. The full width is back when the lines are complete.
- Draw On shows the lines instead of the Stroke node, as long as it is connected. New strokes show while they are drawn, and then only as far as Draw On has come. Bypass it to see everything.
- Fills don't grow along. A stroke that was cut by the eraser counts as several.
- Its keyframes count from the start of the block. They have a row under the layer on the timeline.

## Name of the drawing

A small panel in the corner of the picture shows the way to the selected node, the name of the drawing, and the frame. Yellow means that the drawing doesn't exist yet. It is hidden while playing. View > Name of the drawing turns it off.

## Graph view

The panel to the right of the picture. Blender's node editor is the reference for how it looks and works. Shift+F3 or the Window menu shows and hides it.

**What it shows.** One level at a time: the nodes and groups in one group, and that group's output. The path at the top shows where you are. Double-click or Tab opens a group, or a drawing to show its strokes and fill. Blue makes a picture, purple changes one, green is a group, and gray-blue makes values. Sockets have a color for each type: yellow for pictures, gray for numbers, violet for points, pink for colors, orange for pegs, teal for strokes and light blue for timing.

**Composites.** Every group, and every drawing, has a composite node that puts its inputs on top of each other, and the group's output shows the result. The first drawing on a new layer goes to the composite by itself. An effect between the composite and the output changes the whole group. More composites can be added with Shift+A, to join only some layers. "Flatten" makes the result one layer, so that nothing outside can go between its inputs. It is on for drawings. The output itself has one input, so connecting something else replaces what was there.

**Keys go to the panel under the pointer**, so B, F, G and H keep their meaning over the picture. The "?" button lists all of these:

| Keys | Does |
|---|---|
| Shift+A | Add a layer or an effect, with search |
| Drag between sockets, F | Connect. F on one thing alone connects it to the composite, and on several joins them. Dropping a wire on empty space adds something there |
| Drag off an input | Disconnect, or connect to something else |
| Ctrl+right drag | Cut wires |
| G, or drag | Move. An effect dropped on a wire goes into it |
| X or Delete, Ctrl+X | Delete; delete and reconnect what was on either side |
| Shift+D | Duplicate |
| Ctrl+G, Ctrl+Alt+G | Group, ungroup |
| Tab, Ctrl+Tab | Go into or out of a group; always go out |
| M | Bypass (`DESIGN.md`, section 5.4) |
| O | Organize. Blender has no key for this |
| B, A, Alt+A, L | Box select, select all, select none, select what is connected |
| H, F2 | Collapse, rename |
| Home, period | Show everything, show the selection |
| Middle drag, wheel | Move the view, zoom |

**Choices made**

- A level is arranged automatically until something in it is moved by hand. From then on everything stays put, and new things get a free place. Organize goes back to automatic.
- Grouping here groups the rows on the timeline. Rows that weren't next to each other come together at the front one, which can change what is in front of what.
- A node whose wire is removed leaves the picture but stays on the timeline.
- Nodes that share a layer each show, with their own wires. The layer's name is below their own, and the ones that aren't active are fainter. A new one starts with the wires of the one before it.
- Effects can be renamed. With an empty name, or their type as the name, they go by their type.
- Duplicating something that is on a layer makes a new layer for the copy.
- Only composites take several wires. Every other input takes one, or several from nodes that share a layer. Connecting something else replaces it, and what was there goes back to the group's composite. F with several things selected joins them with a new composite.
- Older scenes get composite nodes when opened, for groups and wherever an effect had several wires. Once saved again, older versions of the program can't open them.
- An effect that isn't connected to anything shows nothing. Its first input brings it into the picture, in that input's place.
- Effects added here work on every frame, unless they get blocks on the timeline.
- Copied layers show the same drawings as the originals, so drawing on one changes both. Their nodes are separate, with their own settings and wires.
- Bypassing is not saved, and has no effect on `render`.
- Under Organize, "Always organize" keeps everything arranged, and "Hide inactive" leaves out drawings that don't show on the current frame, along with effects that only change those. An effect that isn't active, but has a visible input, is left out too, with a dashed wire in its place. Both are remembered.

**Not done yet**

- Groups with inputs, so a group can't be used as an effect
- Grouping the parts of a drawing
- Moving things between groups, other than by grouping and ungrouping
- Frames, reroute points and notes
- Seeing the value on a wire

## Not done yet in the compiler

- Separate textures for blur-like nodes, and nodes whose depth varies by position
- Groups used as modifiers
- Color spaces other than linear sRGB, and masks on fills
- Full checking of plugin shaders when they load. The renderer now reports what is wrong with a shader, but one bad node still stops the whole image, and the message doesn't name the node

## Not done yet in the renderer

- Recovering when the GPU is reset. Work is sent in small batches to avoid it, and a reset is reported as an error
- Keeping built shaders on disk, so opening a project is quicker
- Transparent and HDR image files. PNGs are drawn over white, like the preview

## Not done yet in the window

- Looping groups, and blocks that are always active
- Keyframes that are expressions, a curve editor for keyframes, and rows for each animated setting
- Selecting and changing strokes, and a smoothing setting for the pen
- Erasing only part of a line's width, and erasing boundary lines one at a time. The eraser cuts strokes along their length
- Adding named colors
- Lip-sync for several voices on one layer, and changing single mouths by hand
- Copying sounds, fading them, and selecting them with a box
- Keeping the settings of tools between sessions
- Showing where the pegs of the drawing before were, while placing new ones
- Undo for saving and deleting presets
- The recovery log, and noticing files changed by other programs
- Undo doesn't move to the frame it changes
- Drawing without holding up the interface. The window waits for each pass, up to about 10 ms, or longer if one sample per pixel takes longer
- Preparing drawings before they are first played, so heavy scenes don't stutter the first time through
- egui uses wgpu 30, so `studio-render` does too. Both must be upgraded together

## Not done yet in the data model

- Shared node groups, pinning and "Remove unused"
- Undo for project-level changes such as color models
- Looping groups
- The recovery log, packing to one file, and noticing changes made by other programs
- Loading cels only when needed. Opening is slow for very large scenes until then
