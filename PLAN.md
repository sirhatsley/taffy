# Taffy: First Version Plan

Status: 2026-12-30. The goal is one thin path through the whole program: **draw a stroke, fill it, place it on the timeline, play it back, save and reopen it.**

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
| 11. Sketches, onion skin, holds | Rough drawing that never renders, other frames behind the drawings, and animating on twos, threes and so on | **Built**; to be tried. See "Sketches", "Onion skin" and "Animating on twos" |

| 12. Scenes, sound, rendering | Several scenes in a project, sounds on layers, and videos or pictures from the program | **Built**; to be tried, sound above all. See "Scenes", "Sound" and "Rendering" |
| 13. Placing nodes | Nodes from the graph as blocks, and effects that are always active | **Built**; to be tried. See "Timeline" |
| 14. Displacement, lip-sync, colors | Brushes that push the picture around, types of keyframes, mouths from a sound, cutting, and nodes for colors and light | **Built**; to be tried. See "Keyframes", "Displacement Brush", "Lip-sync" and `NODES.md` |
| 15. Draw On, transform and distort nodes | Strokes that draw themselves, and fourteen nodes in all | **Built**; to be tried. See "Draw On" and `NODES.md` |
| 16. Keyframe rows | Keyframes of nodes inside drawings and in the graph on the timeline, and right clicks that never drag | **Built**; to be tried. See "Timeline" |
| 17. Nodes apart from layers | Every node in the graph under its own name, with its own wires, also if it shares a layer | **Built**; to be tried. See "Graph" and `TIMELINE.md`, section 3 |
| 18. Color, Matte and Generate nodes | Patterns, shapes and light from nothing, more ways to change colors, and nodes for where a picture shows | **Built**; to be tried. See `NODES.md` |
| 19. Movable panels and workspaces | Panels that can be docked anywhere, share tabs or float, and named workspaces. A Color panel, and color models that zoom | **Built**; to be tried. See "Panels and workspaces" and "Colors" |
| 20. Pictures and videos | Bitmaps on drawings, picture sequences and videos, copied into the project or referred to | **Built**; to be tried. See "Pictures and videos" |
| 21. Drawing Pegs, Path Peg, inputs in any order | Pegs as a node of their own in every drawing, a peg that travels along a path, and composites whose inputs can be dragged into order | **Built**; to be tried. See "Pegs", "Path Peg" and "Graph view" |
| 22. Function Editor and more panels | Curves with handles, formulas, a Node Library, Node Groups, Properties, an X-Sheet, Drawings, Notes and History | **Built**; to be tried. See "Function Editor" and "The other panels" |
| 23. Brushes | Flat nibs, stamps, edges, bristles and grain on strokes that stay curves, 73 brushes in a library, a stabilizer, and tools that change strokes | **Built**; to be tried. See "Brushes" |
| 24. Named colors | Groups of colors that are made, named, changed and arranged in the program, with undo | **Built**; to be tried. See "Colors" |
| 25. Plugins | Nodes from other people, made of a description and a shader. A window to import them and turn them on and off | **Built**; to be tried. See `PLUGINS.md`. Program code in plugins comes later |

Left out of the first version: plugins with program code. The built-in stroke, fill and composite nodes still use the public node API, so it gets tested early.

## Code layout

| Crate | Contents | Depends on |
|---|---|---|
| `studio-model` | Scenes, edits, undo, files | Nothing |
| `studio-api` | The node API: what every node uses, built in or not | `studio-model`, png |
| `studio-nodes` | The built-in nodes | `studio-api` |
| `studio-compiler` | Graph to WGSL and GPU data | `studio-nodes` |
| `studio-render` | GPU work, and saving images | compiler, wgpu, png |
| `studio-sound` | Reading and mixing sound files | model, symphonia |
| `studio-media` | Reading and importing pictures and videos | model, compiler, image |
| `studio-plugins` | Reading, checking and installing plugins | model, compiler, naga, zip |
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
cargo run --release -p studio-render --example brushes brushes.png
```

`studio-app` opens Taffy. The built programs are `taffy` and `taffy-cli`; the crates keep their `studio` names. `demo` makes the running girl from the pictures in the README, and `demo my-demo walk` makes a plain walking figure, which is smaller and quicker to draw. `render` draws one frame on the graphics card. `preview.html` plays the scene in Chrome or Edge, which is useful for sharing. `speed` times the renderer, and `brushes` draws every brush there is.

| In the program | Does |
|---|---|
| Space | Play or pause. Hold it and drag to move the view with any tool |
| Left, Right | Previous or next frame |
| Home, End | First or last frame |
| Drag on the ruler | Scrub |
| B, E | Brush and eraser, which belong to the Brush node. With the sketch selected, E erases that. E again goes back to the tool before, so a pen button set to E switches between the two |
| Shift, and Ctrl as well, with the brush | A straight line, and one in steps of 15 degrees |
| U | Shapes: lines, rectangles and ellipses with the brush. Shift makes them even, Ctrl starts in the middle |
| R | Reshape: push, smooth, thicken or thin strokes |
| V | Select: draw around strokes, or click one. Shift adds more, Ctrl takes some away. "New drawing from selection", beside the tool and in the right-click menu, cuts them out and puts them on a new drawing on a layer of its own, for as long as the old drawing shows. Delete, cut and copy only take what is selected |
| K, Y | Restyle: gives strokes the brush that is chosen now. Pick brush: goes on with that of a stroke |
| [, ] | Smaller or larger brush or eraser. With a tool that has no size, this changes the Brush |
| G, L | Fill, and lines that close gaps, which belong to the Fill node. Shift+click removes a fill |
| P | Peg, which belongs to the Drawing Pegs node |
| S | The sketch of a drawing that has one. See "Sketches" |
| H | Move the view |
| Right click on the picture, or the side button of a pen. It can slip or take long; the menu opens where you pressed | Select another node, cut and paste, or follow a peg |
| Ctrl+C, Ctrl+X, Ctrl+V on the picture | Copy, cut or paste what the selected node holds |
| Space+drag, middle drag, wheel | Move or zoom the view with any tool |
| F | Fit the page |
| N | New drawing on this frame |
| Ctrl+Shift+N, Ctrl+Shift+G | New layer, new group. They go above the selected row, or into the selected group. Buttons for both are above the names on the timeline, and in the playback bar |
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

**Workspaces** are arrangements with a name. The list is at the right end of the menu bar, and in the Window menu. Animation, Drawing, Nodes and Motion are always there. Changes stay with a workspace, also after closing the program, until "Reset to saved layout". So a workspace from before there were new panels shows them after that, or one by one from the Window menu. "Save as new workspace" keeps your own, which can be saved over, renamed and deleted. They belong to the program and not to a project.

In the code, `workspace.rs` has the places of the panels and `dock.rs` shows and moves them.

## The other panels

All of them are in the Window menu. One that isn't open yet comes up as a tab beside a panel that it goes with.

| Panel | For |
|---|---|
| Function Editor | Keyframes as curves, and formulas. See below |
| Node Library | Every node, with what it does. Drag one into the graph, onto a wire, or onto the timeline; a double click adds it too. The star keeps it at the top. The search also looks through the descriptions |
| Node Groups | Presets, and the groups in the scene. See "Presets" |
| Properties | The settings of the selected node. While this shows, they aren't over the picture |
| X-Sheet | Layers side by side, with the frames from top to bottom. A right click shows another drawing, or copies or removes one |
| Drawings | Small pictures of what is on the selected layer. A click shows a drawing from this frame on, so that it can be used again. A right click renames it, or goes to where it shows |
| Notes | What still has to be done, and on which frame. A corner on the frame numbers marks a note until it is ticked off. Notes are saved with the scene |
| History | Every step since the scene was opened. A click goes back or forward to it |

## Function Editor

The one in Toon Boom Harmony is the reference. It shows the numbers of the selected node over time. The name of one makes it the active curve, and the dot shows or hides it. "Other animated nodes" can be shown behind it to compare them. Keys belong to it while the pointer is over it.

| In the graph | Does |
|---|---|
| Drag a keyframe | Move it, or everything that is selected. Shift keeps to one direction, and Ctrl to whole numbers |
| Double-click the curve | Add a keyframe there |
| Drag a handle | Shape the curve. With Ctrl, the other side stays, which makes a corner |
| Drag on an empty place, A | Select several, or all |
| X or Delete | Delete them |
| Drag on the frame numbers | Scrub |
| Wheel, middle drag | Zoom and move. With Ctrl or Shift, the wheel zooms in one direction only |
| Home, period | Show all curves, or what is selected |

The buttons above it set the type of the selected keyframes. The frame and the value can be typed there as well.

**Formulas.** A keyframe of the type Expression follows a formula until the next one, such as `value + wave(24, 10)`. The panel lists all names and functions behind the "?" button, with examples to start from. `value` is the number of the keyframe itself, `t` counts frames from the start of the block, and `frame` is the frame of the scene. Angles are in degrees. A formula with a mistake says what is wrong, and leaves the keyframe's own number.

## Tools

Tools belong to the selected node, and the bar at the top shows them with their settings. Clicking a drawing on the timeline selects its Brush node. The letter of a tool of the Fill node selects that node, and the other way round.

**Right-clicking the picture** opens two lists. On the right are commands. On the left are the nodes beside the selected one, such as Brush and Fill, and below them what is one level up, such as other layers in the group. Typing searches both.

## Brushes

The **Brush** node has the strokes of a drawing. It gives its **Timing**, which is what says when each drawing shows, to the other nodes of the drawing. It also gives the strokes themselves, for nodes such as Draw On. Until December 2026 it was called Stroke.

The **Brushes** panel has every brush, with a picture of what it draws. It is for the Brush node that is selected. It is part of the Drawing workspace. In others, open it from the Window menu, or click the name of the brush in the bar at the top.

- **Library:** 73 brushes under eleven headings, a search, and favorites with the star. Clicking one changes the brush, but not the color or the stabilizer.
- **Settings:** everything about the brush. The picture at the top follows. A double click on a slider goes back to the default.
- **Your own:** "Save as..." keeps the settings under a name. A right click renames or deletes it. "More" saves all of yours to a file, and reads such files. They belong to the program and not to a project.

**It stays a vector brush.** A stroke is still a curve with a width at each point. The brush is saved beside it, as its settings, and what it looks like is worked out for each sample. So it is sharp at any size, it bends along with deformers, and another brush can be put on it later. A plain round line has no brush at all, and draws as quickly as before.

| Settings | What they do |
|---|---|
| Size, Opacity, Stabilizer | In the bar at the top. The stabilizer evens out the path without falling behind the pen |
| Pen | Width and opacity of the lightest touch, how pressure feels, and what speed does |
| Path | Tapers at both ends, a string that pulls the brush, and drawing behind the other strokes |
| Tip | A line or one of 23 stamps, roundness and angle for flat nibs, softness, flat ends |
| Stamps | Spacing, count, scatter, flow, building up, and how much size, angle and flow vary |
| Edge | Roughness, and paint that gathers at the edge |
| Bristles | Hairs, the gaps between them, and how dry they are |
| Grain | Paper, canvas, chalk, dots, hatching and others. It stays on the page, or is new for each stroke, which makes it move with the animation |
| Color | Hue and lightness that vary from stamp to stamp, or from stroke to stroke |

**What the hand does is kept in the curve:** pressure, speed, tapers and the stabilizer change its places and widths while drawing. Everything else is only the look, and can be changed with **Restyle** (K).

- **Opacity follows the width.** Where a stroke is narrower, the pen was pressed less. If the width hardly changes (Lightest from 95% on), the points keep an opacity instead, like those of a sketch.
- **The eraser** also takes whole strokes, or what sticks out behind a crossing. What is left keeps its stamps where they were, and so do strokes that grow with Draw On.
- **Fills** go by the line in the middle and its width, not by the look. A stamp or a rough edge doesn't change where a fill ends.
- **Speed** is the distance between two reports of the pen, so it depends a little on the tablet. A mouse has no pressure, but speed and tapers work.
- Pictures in lists show every stroke as a plain line.

### Compared with other programs

What other programs have for the same things, and what Taffy does:

| Elsewhere | Here |
|---|---|
| Toon Boom Harmony: solid vector brushes with a size, roundness and angle, and textured vector brushes that use bitmaps | Both in one. Grain and stamps are formulas and curves instead of bitmaps |
| Harmony: smoothing of the center line; Procreate: StreamLine; Clip Studio Paint: stabilization | Stabilizer, and Pull string |
| Illustrator: calligraphic, scatter, art, bristle and pattern brushes | Flat nibs, stamps with scatter, bristles, and stamps that follow the line. Stretching a picture along the line (art brushes) is missing |
| Procreate: taper, shape, grain, and dynamics for speed and jitter. Harmony: size by pressure, speed or tilt, and tapers | Path, Tip, Grain, Pen and the Vary settings. Tilt is missing |
| Krita: sensors for pressure, speed, drawing angle, and random values for each dab or stroke | Pressure, speed, Follow the line, and random values. Each sensor has a fixed purpose here |
| Clip Studio Paint: spraying effect, starting and ending, watercolor edge, vector eraser, redrawing the width of lines | Scatter and Count, tapers, Wet edge, "Up to crossings", and Reshape |

Sources: [Harmony: Brush Tool Properties](https://docs.toonboom.com/help/harmony-25/essentials/reference/tool-properties/brush-tool-properties.html), [Harmony: Creating a Solid Brush](https://docs.toonboom.com/help/harmony-24/premium/drawing/create-solid-brush.html), [Illustrator: Brushes](https://learn.adobe.com/illustrator/using/brushes.html), [Procreate: Brush Studio Settings](https://help.procreate.com/procreate/handbook/brushes/brush-studio-settings), [Krita: Sensors](https://docs.krita.org/Sensors), [Clip Studio Paint: Customizing brush tools](https://help.clip-studio.com/en-us/manual_en/240_brushes/Customizing_brush_tools.htm).

## Pegs

Pegs belong to the **Drawing Pegs** node, which P adds to a drawing that has none. It gets its timing from the Brush node, like Fill, so all of them change on the same frames. If every drawing needs pegs, see "What new drawings are made of".

1. Select a drawing, press P, and click to place a peg. Drag it to move it. Its name is in the bar at the top.
2. On the layer's other drawings, the first click places the same peg again.
3. Go to a frame where another layer is in the right place, select that layer, right-click the picture and choose one of these:

| Command | Node | Does |
|---|---|---|
| Follow a peg | Follow Peg | Moves, turns and scales with it |
| Follow a peg on a spring | Spring Constraint | The same, but late, too far, and then settling. **Tension** is how hard it pulls, **Inertia** how much speed it keeps |
| Stretch between two pegs | Two-Point Constraint | Keeps both ends on their peg. **Volume** makes it thinner as it gets longer |

**In the graph**, the Drawing Pegs node has an output called **Pegs**, which goes into the composite of the drawing. From there on, the pegs are part of the picture: they go wherever its yellow wire goes, through every transform, deformer and composite. Connect a yellow output to the **Peg** of anything that uses one, or drop it on a **Get Peg**, and choose a peg from the list. It lists the pegs in that picture. The place is the one at that point, so after a transform it is where the transform puts it. Taking the wire away leaves nothing to follow.

You can also choose a peg from the list without connecting a picture. Then it is where it shows in the finished picture, and an orange wire from its drawing says which one it uses. Without the wire from Drawing Pegs into the composite, nothing outside of the drawing gets its pegs.

"Rest frame" is the frame on which everything stays where it was drawn. The constraints are modeled on the ones in Toon Boom Harmony. **Get Peg** gives a peg's place to any other node, as a point or as numbers.

## Moving in steps

Something can move at the same moments as the drawings change, such as a character whose feet shouldn't slide. Right-click the picture and choose one of these:

| Command | Does |
|---|---|
| Move with each drawing | Moves what is selected once more at every new drawing on its layer |
| Move at marks | The same at marks that you set, so it needs no drawings |

Both add a **Peg**, which is selected: drag its handles to say what happens each time. They work from this frame on, which is the rest frame.

- **Peg** is a movement, turn and scale that you set by hand. Connect its "Transformation" to a Timed Transform. Its "Peg" is a place, for Follow Peg and the constraints. With keyframes, each step uses what the Peg has when it happens.
- **Timed Transform** puts the steps together. Moves and turns add up and sizes multiply, around a pivot that goes along. Its "Timing" takes that of a drawing, a Brush or Lip-Sync, or the marks of Timing Marks.
- **Strength** says how much of it all is applied. It can have keyframes, and at 0 the picture is as it was drawn.
- **Offset** is in frames. At -1, each step comes one frame before its drawing.
- **Rest frame** is where the picture stays as it was drawn. Before it, the steps are taken back.
- A new drawing is a step, also when a loop begins again. A held drawing and a gap aren't.
- **Timing Marks** has a row on the timeline. The diamond beside "Mark" adds or removes one on this frame, and so does the menu of the row. Marks can be moved, copied and deleted there like keyframes, which is what they are saved as.
- In the graph, a drawing has its **Timing** as an output beside its pegs. Connecting it does so for every drawing on the layer, and for those that are added later.

## Path Peg

A peg that travels along a path. Right-click the picture and choose "Follow a path" to make what is selected follow a new one, or add **Path Peg** in the graph and connect its peg.

1. Click to add points, or drag to pull out handles. Shift+click makes a corner. A click on the first point closes the path, and Enter or a double-click finishes it.
2. Animate **Progress** from 0 to 100, with keyframes or in the Function Editor.

Afterwards, drag the points and their handles in the picture. "Add or remove points" is a second tool. **Even speed** makes the same progress cover the same distance everywhere. **Turn along** gives the peg the direction of the path. A closed path goes round, also past 100.

## Colors

Click a color to open its picker. For a color model, choose "Color model", add PNG files, and click on the picture. The files are copied to `color-models` in the project folder. After a change in a paint program, everything that uses them follows within about a second.

- **Zoom** into a color model with the wheel or the buttons below it, and **move** it with Space+drag or the middle button. "Fit" shows all of it again.
- **The Color panel** (Window > Color) shows the same as the color button of the tool in use, and stays open. A picture in it is as large as the panel. With a tool that has no color, it shows the brush's.

**Named colors** belong to the project, in groups such as one for each character. Everything that uses one follows when it changes. The groups are on top, and the colors of the chosen group are below.

- **Add** one with "+ Color". It starts as a copy of the color in use, is chosen right away, and waits for a name. "Add to named colors" does the same for a color from the wheel or a picture. The first color makes the first group.
- **Change** the chosen color with the pencil, or double-click any color. The wheel shows below the list, or in a window if the panel is too low. A code such as `#FF7397` can be typed.
- **Rename** a color or a group with a double click on its name.
- **Arrange** colors and groups by dragging. A color dropped on a group moves there, and drawings keep it.
- **Duplicate** a group for a night scene or another costume. The copy has colors of its own, so drawings stay with the first one.
- **Delete** from the menu of the right button. If the open scene uses the color, the program asks first. What used it is magenta until it gets another color. A tool that had it goes on with the same color.
- The button with four squares shows only the colors, without names.
- All of this can be undone, until colors are changed while another scene shows.

In the code, `colors.rs` in `studio-app` is the list, and `commands/colors.rs` in `studio-model` has the changes.

## Presets

Right-click a group or a drawing in the graph and choose "Save as preset". Presets are in the lists of things to add. The Node Groups panel lists them all.

- **Add** one with a double click, or drag it into the graph or onto the timeline.
- **Organize** them in folders: drag a preset onto a heading, or use the menu behind the three dots.
- **Update** one from the selected group or drawing, or open it in the graph to edit it. What was made from it before stays as it is.
- Rename, duplicate and delete are in the same menu.
- **Groups in this scene** are below. They can be opened, renamed, ungrouped, deleted, or saved as a preset.

Saving one as "Drawing" changes what all new drawings are made of. Presets are stored per project, by decision, so that a project stays portable.

## Sketches

A sketch is a **Brush** node with **Sketch** turned on in its settings. New drawings don't have one until the project adds it:

1. Right-click the picture and choose "Add to this drawing", then Brush.
2. Turn on **Sketch** in its settings: in Properties, over the picture, or in the graph. It goes behind the lines of the drawing, unless its composite has an order of its own.
3. Choose its **Default color** and **Default brush**, such as "Sketch pencil".
4. Right-click the picture and choose "Use for new drawings".

- **S** goes to the sketch of a drawing, and **B** back to its lines. The other tools work on the one that is selected.
- It has the timing of the drawing, and its own strokes.
- It only shows in the editor. `render` and `preview` always leave it out, also behind Draw On.
- View > Sketches shows or hides all of them. This switch comes from the node type, so plugins can add their own there.
- Scenes from before had Sketch nodes. They become such a Brush when they are opened, in blue and with the pencil, and look the same. A preset that has one changes as well.

## What new drawings are made of

A new drawing has a **Brush** and a **Fill**, on purpose. Each project is meant to add what it needs: a sketch or two, Drawing Pegs, a Line boil. Set up one drawing, right-click the picture, and choose **Use for new drawings**. The button is in the Node Groups panel as well. This belongs to the project. Drawings that are there stay as they are, and "Reset" in the menu of the preset "Drawing" goes back.

**Defaults of a Brush.** Every Brush node says which color and brush it starts with. Without a color, it is the named color "Line", if there is one. A brush of your own is copied into the project, so it works on another computer. What you pick while drawing stays until the project is closed, for all Brushes with the same defaults. Changing a default starts with that right away.

## Tutorial

**Tutorial...** on the start screen makes a project and shows how to draw something in it, step by step. **Help > Tutorial** does the same in the project that is open. It goes through what is above: named colors, a sketch, and "Use for new drawings".

- The card says what to do, and a pink line shows where. It notices when a step is done. Nothing has to be done in a certain way, and "Skip" goes on without it.
- The number at the top is a list of all steps. The card can be dragged away.
- `TUTORIAL.md` says how to change it.

## Onion skin

Modeled on OpenToonz. The button beside the frame rate, or O, turns it on.

- **Markers** above the frame numbers say which frames show, in two lanes. A click adds one or removes it. Dragging changes none.
  - **Fixed**, in blue, stay on their frame wherever the playhead goes. They are saved in the scene.
  - **Relative**, in red and green, keep their distance from the playhead. They are kept in your settings.
- **The handle** on the playhead, half red and half green, moves the playhead. Double-click it to turn the onion skin on or off. While it is off, the markers are hollow, and clicking one turns it on.
- **Right-click a marker** to give it an opacity of its own, which shows as a ring. Otherwise relative ones are fainter further away.
- **All layers / This layer** switches between everything and the selected layer or group.
- **The button on each layer** includes it, or leaves it out. This is saved in the scene.
- The "..." menu has the number of frames, the colors and the opacity.
- Each layer's other frames are right behind it, deformed as they are on their frame. A drawing that hasn't changed isn't shown twice. Playing hides the onion skin.

## Animating on twos

A **Hold** node keeps showing a picture for some frames. It holds only what is connected to it, so a character can be on twos while the camera moves on ones. Add it like any effect. At first it comes after the composite, where it holds everything. To hold only one drawing or group, right-click that, choose "Connect to..." and pick the Hold.

- **Markers** say for how many frames each picture stays, up to the next marker. A new Hold has one for twos on the current frame, and before the first one it is on ones. They are on the row of the Hold, or in its block. Right-click a frame there for ones, twos, threes, fours or another number. They can be moved, copied and deleted like keyframes.
- **What is before it is held:** drawings, effects, keyframes, springs, and noise that moves by itself. What comes after it moves on every frame. That includes effects that are added to the whole scene later, unless you connect them to something before the Hold.
- **Several Holds** can follow each other. Each one asks the one before for the frame that it holds.
- **With a block,** it only works on the frames of that block.
- **Tools change the picture that shows.** On twos from the first frame, drawing on frame 6 changes frame 5 of what is held, and frame 6 of everything else. Beside the frame rate, "draws on 5" says so.
- **Onion skin markers** count the pictures of the selected layer, so "2 before" is four frames on twos. With nothing selected, they count the frames where any drawing can change. A fixed marker goes to the first frame of such a picture, too.
- A **Timed Transform** follows the drawing itself. Put it before the Hold to keep them together.
- Sound isn't affected, and neither is the rate of the project, such as 24 fps.

A scene from before there were Holds gets one before its output, with the frame rates that it had.

## Scenes

The menu with the scene's name, beside View, lists the scenes of the project. A new scene has only an output and a composite. Press N for the first drawing, or add anything else. It also adds, duplicates, renames, reorders and deletes them. Each scene keeps its undo steps and unsaved changes while another one shows, and saving writes them all. Deleting takes a scene out of the project, but leaves its files in `scenes`.

## Sound

- **Import** WAV, MP3, Ogg Vorbis, FLAC, AAC or AIFF files with File > Import sound, from the timeline's right-click menu or Shift+A, or by dropping them on the window. They are copied to `sounds` in the project folder.
- **Any layer** can have sounds, also beside drawings or effects, where they get the lower part of the row. Two sounds can't overlap on one layer, so a second one gets a layer of its own.
- Drag a sound to move it, drag its ends to trim it, and right-click it for its volume. Hiding a layer with M silences it while editing.
- **Scrub sound**, below the picture, plays a short piece whenever the current frame changes. Playback itself always has sound.

## Pictures and videos

File > Import, "Import" in the timeline's right-click menu, Shift+A, or dropping files on the window.

| Import | Becomes |
|---|---|
| A picture | A layer with a **Bitmap** drawing, which stays until the end of the scene. If the selected layer has bitmaps already, it goes there, on the current frame |
| Several pictures, the first of a numbered series, or a folder | A **Bitmap Sequence**, one picture for each frame. Picked with "Picture...", they are single drawings on a Bitmap layer instead |
| A video | A **Video**, at its own speed whatever the frame rate of the project is. This needs [ffmpeg](https://ffmpeg.org), installed or beside the program |

- **A Bitmap layer works like one with strokes:** N makes a new drawing, blocks can be moved, held, copied and looped, and the onion skin and Lip-Sync work too. "Load picture..." puts a file on the current frame, and "Replace..." changes it everywhere that the drawing shows.
- **Pictures and strokes together:** press B on a Bitmap layer to draw over the picture, on the same drawings. Bitmap can also be added to a layer with strokes, where it is at the back.
- **Offset** says how many frames of a sequence or a video are skipped. Trimming the start of a block changes it, so that the rest stays where it is. Each copy of a block has its own.
- Sequences have **Hold** for animating on twos and so on, and videos have **Speed**. Both can stop, repeat or disappear at the end.
- Drag the middle of a picture to move it, and a corner to scale it. **Smooth** can be turned off for pixel art.

**Copied or referred to.** Files are copied into `media` in the project folder. With "Refer to files instead of copying", which is in the Import menu and beside the buttons of these nodes, the project only knows where they are. That also counts for sounds, and is off again when the project is opened. "Copy into project" on the node does it later.

**Media not found.** A picture that says so shows instead of a file that is missing or can't be read, also in rendered files, and the status bar has the name. When the file is back, or was changed in another program, the picture follows within about a second.

PNG, JPEG, WebP, GIF, BMP, TIFF and TGA files can be used, up to 16384 pixels wide. They are read with 8 bits per color.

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
- Areas are found from where the curves cross, not from pixels. A fill's outline is made of pieces of the boundary lines, so neighbouring fills share the same curves. The method is described in `studio-nodes/src/drawing/region.rs`.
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

`crates/studio-app/src/theme.rs` has every color, font and icon of the interface, and the parts that all panels share. The brand colors are in `brand.rs`, and the interface is made from them: panels are Licorice, text is Wax paper, and Strawberry pink always means "chosen" or the main button. The playhead is Wax paper. On Windows, the menu bar is also the title bar (`window.rs`). Drawings are blue, effects purple, groups green and sounds teal, in the timeline as in the graph. The start screen (`start.rs`) has layers of color that roll slowly, like folded taffy; they are functions of the time, drawn as meshes. The letters are [Inter](https://rsms.me/inter/), which is included under the SIL Open Font License.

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
| Shift+A, or right-click an empty place | Add a drawing, any node, a layer, a group or a sound. A drawing or an effect goes on the selected layer if there is room and it holds the same kind, and otherwise gets a new layer in front. A right click adds at the frame that was clicked. See "Adding nodes" |
| Shift+P, or "Place node" | Put a block on this frame with something that exists: a drawing, effect or group that is only in the graph, or one that has blocks already. It always goes on the layer it is on, since nothing can be on two |
| Right-click a block or a name, then "Connect to..." | Connect it to a node in the same group without opening the graph: a drawing to a deformer, or a deformer to a certain composite. An effect that is picked moves to right after what is connected to it, before whatever came next. The list has every input that fits, with a search box. The block of a drawing connects the whole drawing, not only its Brush. The name of a layer connects everything on it |
| Drag a block | Move it, also to another layer. With Ctrl, copy it |
| Drag its start or end | Trim it, or hold it for longer |
| Drag the line between two drawings | Change when the second one starts |
| Drag on an empty place, or Shift+drag anywhere | Select with a box |
| X or Delete | Delete the selected blocks or keyframes. After clicking a name, delete that layer or group |
| Shift+D | Duplicate, then click to place |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste blocks or keyframes at the current frame. Keyframes go back to their own node, or to another one of the same type if you select that or its layer |
| Drag a name | Reorder rows, or move them into and out of groups |
| Double-click a name, or F2 | Rename |
| Right click | New layer, new group, loop, make unique, remove a drawing, add keyframes, and the type of a keyframe. Below the names, it adds a layer at the front |

**Keyframe rows.** Nodes without a block have a row for their keyframes, as soon as they have any: nodes inside drawings, such as Draw On, under their layer, and effects that are only in the graph below the rows of their group. Keyframes there are edited like all others, and a click on the name selects the node. The triangle on the layer hides them, and "Show" → "Keyframes of other nodes" hides all of them. Trimming the start of a drawing leaves its keyframes on the same frames of the scene.

**Always active.** An effect with this switch also works on frames without a block, going on from the block before. That includes frames where its layer has a block with another effect: both apply, and the one with the block comes last. Effects made in the graph have it on, and effects made on the timeline have it off. The switch is on the node and in the block's right-click menu, and a thin line on the timeline shows it. Deleting the last block of such an effect puts it back into the graph alone. Drawings don't have this: once they have a block, they only show in their blocks. One that was made in the graph goes back there with its last block, with everything that was drawn.

**Keyframes.** Any number on any effect can have them. The diamond beside a setting adds or removes one; I does it for the whole effect. Once a setting is animated, changing it on another frame adds a keyframe there. Keyframes count from the start of the block, so they move with it.

Each keyframe has a type, which says how the value goes on from there. Right-click a keyframe to change it: on the timeline, in the panel over the picture, or on the node. A new keyframe gets the type of the one before.

| Type | Shape | The value |
|---|---|---|
| Smooth | Round | Goes to the next keyframe gently, and never past either value |
| Sharp | Diamond | Goes there in a straight line |
| Hold | Square | Stays until the next keyframe |
| Curve | Round, with handles | Follows the handles in the Function Editor, and may go past either value |
| Expression | Triangle | Follows a formula, see "Function Editor" |

**Controls over the picture** show for the selected effect while it is active. They come from the node type (`COMPILER.md`, section 6), so effects in plugins get them too.

## Effects

| Effect | What it does | How to start |
|---|---|---|
| Curve deform | Bends a drawing along a curve | Click along the part to bend, then double-click or press Enter. After that, drag the points |
| Mesh warp | Warps a drawing with a grid of points | Drag a frame around the part to warp, then drag the points. With Shift, nearby points come along |
| Line boil | Moves lines a little, differently on every frame or every few. "Boil texture" does the same with the grain, rough edges and dry spots of brushes; with an Amount of 0, only those move. Stamps stay in their places | Open the drawing in the graph (double-click it), add the effect, and drop it on the wire from Stroke. The fills then stay still |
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
2. Select the layer for the mouth, which needs a drawing, and add **Lip-Sync** with Shift+A over the timeline. It goes into the drawing, connected to the Timing of its Brush node.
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
- Draw On shows the lines instead of the Brush node, as long as it is connected. New strokes show while they are drawn, and then only as far as Draw On has come. Bypass it to see everything.
- Fills don't grow along. A stroke that was cut by the eraser counts as several.
- Its keyframes count from the start of the block. They have a row under the layer on the timeline.

## Name of the drawing

A small panel in the corner of the picture shows the way to the selected node, the name of the drawing, and the frame. Yellow means that the drawing doesn't exist yet. It is hidden while playing. View > Name of the drawing turns it off.

## Graph view

The panel to the right of the picture. Blender's node editor is the reference for how it looks and works. Shift+F3 or the Window menu shows and hides it.

**What it shows.** One level at a time: the nodes and groups in one group, and that group's output. The path at the top shows where you are. Double-click or Tab opens a group, or a drawing to show its strokes and fill. Blue makes a picture, purple changes one, green is a group, and gray-blue makes values. Sockets have a color for each type: yellow for pictures, gray for numbers, violet for points, pink for colors, orange for a peg or the pegs of a drawing, teal for strokes and light blue for timing.

**Composites.** Every group, and every drawing, has a composite node that puts its inputs on top of each other, and the group's output shows the result. The first drawing on a new layer goes to the composite by itself. An effect between the composite and the output changes the whole group. More composites can be added with Shift+A, to join only some layers. "Flatten" makes the result one layer, so that nothing outside can go between its inputs. It is on for drawings.

**The order of the inputs** is a list on the composite, with the front one on top. Drag a row to another place, or use its arrows; with Shift they go all the way. A wire can also be dropped between two rows. The rows on the timeline follow where they can. Where they can't, such as for an effect that has no row, the composite keeps an order of its own. Moving a row on the timeline later puts it back in charge of that row.

The output itself has one input, so connecting something else replaces what was there.

### Adding nodes

Every node is in the lists of both the graph and the timeline, and can be dragged to both from the Node Library. Where it goes depends on what it is for:

- **Brush, Fill and Bitmap** have drawings. None of them needs another: a Fill can be drawn with its own Line tool.
- **In the graph**, they and the Drawing preset are only added there, without a row on the timeline. Such a thing has one drawing, which shows on every frame, and can be drawn on once it is connected. "Place node" gives it a block, starting with that drawing, and N does so as well, since a second drawing needs frames. Its pegs can be used once it is on the timeline.
- **Nothing that is added in the graph is connected at first.** F connects it to the composite, and dropping an effect on a wire puts it in there.
- **Layers in a drawing:** with something inside of an open drawing selected, a new layer, group or node goes in there. Its frames count from the start of the drawing's block, so it moves, repeats and is copied along with that. Sounds can't be on such a layer.
- **On the timeline**, they get a layer, or use an empty one that is selected.
- **To share the drawings of a Brush,** connect its Timing to one of them. That one leaves the timeline and shows on the frames of the Brush. If something was drawn with it already, this is refused, so that nothing gets lost. Added on the timeline beside a Brush, they are connected already.
- **Drawing Pegs and Draw On** work with a Brush, and say so while they aren't connected to one.
- **Inside a drawing** there can be any number of each. The first one shares its strokes, fills and pegs with the others, and a later one, such as "Brush 2", has its own. A preset can go into a drawing, too, and nodes there can be grouped and deleted like anywhere else.
- **On the timeline, with a layer of drawings selected,** they go into the drawing on this frame, and into no other. With nothing selected, or no drawing on this frame, they are by themselves. Only a Drawing Pegs and Draw On come with a new drawing then. What every new drawing should have belongs in its preset.
- **Lip-Sync** decides which drawing shows. It goes into the selected drawing, or is connected to the selected Brush.
- **Values, pegs and composites** have no block, because they work on every frame. Adding one on the timeline puts it in the graph and selects it there.

### Tags

Tag a node, a drawing or a group with one of eight colors: Strawberry, Orange, Lemon, Lime, Mint, Blueberry, Grape or Vanilla. The menus of the graph and of a row on the timeline have a row of dots for it. T in the graph gives the color that was used last, or takes the tag away. Tagged things have a dot of that color in the graph and on the timeline. What a color stands for is up to you: they all do the same.

- While a group or a drawing is selected, what is tagged in it shows as a list of buttons over the picture, at the top right. A click selects a node, and opens a group or drawing in it. The arrow goes up to the group around it. The list stays while you pick things in it, and goes away when you select something that isn't a group.
- The menu for the right mouse button over the picture has tagged nodes at the top of its list: first the ones in what is selected, then the ones a level up. Both lists are sorted by color, and then from front to back.

- Tags don't add rows to the timeline. A closed group or layer hides everything in it.
- A drawing opens like any other group: the triangle on the row of its layer shows what is in it, which is every node, and any layers and groups of its own. That is the drawing on the current frame, so another one on the same layer has other rows, and between them there are none. The rows below go to their new places, unless "Show" → "Keep room for open drawings" is on. Playing leaves the rows as they are. Drawings start closed, and one with keyframes starts open.
- The row of a layer stands for the first tagged node in its drawing, which gets selected with it. (A "Brush 2" comes after a "Brush".) That is the Brush, or in a bitmap the picture, unless you change the tags.
- Selecting a group selects the first tagged node that is only in its graph.
- A tag on a node in a drawing goes for that node alone.

**Keys go to the panel under the pointer**, so B, F, G and H keep their meaning over the picture. The "?" button lists all of these:

| Keys | Does |
|---|---|
| Shift+A | Add a layer or any node, with search |
| Drag between sockets, F | Connect. F on one thing alone connects it to the composite, and on several joins them. Dropping a wire on empty space adds something there |
| Drag off an input | Disconnect, or connect to something else |
| Ctrl+right drag | Cut wires |
| G, or drag | Move. An effect dropped on a wire goes into it |
| X or Delete, Ctrl+X | Delete; delete and reconnect what was on either side |
| Shift+D | Duplicate |
| Ctrl+G, Ctrl+Alt+G | Group, ungroup |
| Tab, Ctrl+Tab | Go into or out of a group; always go out |
| M | Bypass (`DESIGN.md`, section 5.4) |
| T | Tag, or take the tag away |
| O | Organize. Blender has no key for this |
| B, A, Alt+A, L | Box select, select all, select none, select what is connected |
| H, F2 | Collapse, rename |
| Home, period | Show everything, show the selection |
| Middle drag, wheel | Move the view, zoom |

**Choices made**

- A level is arranged automatically until something in it is moved by hand. From then on everything stays put, and new things get a free place. Organize goes back to automatic.
- Grouping here groups the rows on the timeline. Nodes without a row are only grouped in the graph. Rows that weren't next to each other come together at the front one, which can change what is in front of what.
- A node whose wire is removed leaves the picture but stays on the timeline.
- Nodes that share a layer each show, with their own wires. The layer's name is below their own, and the ones that aren't active are fainter. A new one starts with the wires of the one before it.
- Effects can be renamed. With an empty name, or their type as the name, they go by their type.
- Duplicating something that is on a layer makes a new layer for the copy.
- Only composites take several wires. Every other input takes one, or several from nodes that share a layer. Connecting something else replaces it, and what was there goes back to the group's composite. F with several things selected joins them with a new composite.
- Older scenes get composite nodes when opened, for groups and wherever an effect had several wires. Once saved again, older versions of the program can't open them.
- An effect that is added on the timeline goes after the composite, so it changes the whole group. Connecting a drawing to it moves it to right after that drawing. One that isn't connected to anything shows nothing, and its first input brings it into the picture, in that input's place.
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

## Not done yet in the renderer

- Recovering when the GPU is reset, such as by a plugin with an endless loop. Work is sent in small batches to avoid it, and a reset is reported as an error
- Keeping built shaders on disk, so opening a project is quicker
- Pictures from files with more than 8 bits per color
- Transparent and HDR image files. PNGs are drawn over white, like the preview

## Not done yet in the window

- Looping groups, and blocks that are always active
- Rows on the timeline for each animated setting, and copying keyframes in the Function Editor
- Formulas that read other nodes. Wires can do that for now
- Typing drawing names into the X-Sheet
- Moving, turning and resizing selected strokes, and moving their single points. Reshape and Restyle change strokes that are there
- Taking the fills along when selected strokes move to a new drawing, and selecting only a part of a stroke
- The tilt and the turn of a pen, which the window library doesn't pass on
- Stamps drawn by the user, and pictures that are stretched along a stroke
- A second brush inside of a brush, and blending with what is under a stroke
- Erasing only part of a line's width, and erasing boundary lines one at a time. The eraser cuts strokes along their length
- Giving everything that uses one named color another one, and swapping a whole group, such as day for night
- Importing and exporting groups of named colors
- Lip-sync for several voices on one layer, and changing single mouths by hand
- The sound of videos. Import it as a sound for now
- Dragging a video inside its block, and small pictures on blocks
- Bitmaps in the web page that `preview` makes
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

- Shared node groups that stay linked to where they were made from, pinning and "Remove unused"
- Undo for project-level changes other than named colors
- Looping groups
- The recovery log, packing to one file, and noticing changes made by other programs
- Loading cels only when needed. Opening is slow for very large scenes until then
