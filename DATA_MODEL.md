# Project Data Model

Status: draft 4, 2026-12-29. Partly implemented in `crates/studio-model`; `PLAN.md` lists what is missing. Companion to `DESIGN.md`, `COMPILER.md` and `TIMELINE.md`.

## 1. Goals

1. **Portable.** A project is an ordinary folder that can be copied, zipped or moved between operating systems.
2. **Easy to interface with.** Any language that reads JSON can read a project. The format is documented and has published schemas.
3. **One way to make changes.** The UI, tools, plugins and scripts all use the same model and the same edits.
4. **Safe.** A crash, a missing plugin or an unknown field never loses work.

## 2. Files

```
my-film/
  project.json              name, defaults, scene order, plugins used
  color-models/
    <id>.json               named colors, with an optional reference drawing
    <id>.png                a picture to take colors from
  presets/
    <id>.json               one node group preset
  sounds/                   imported sound files
  media/                    imported pictures and videos, and a folder for each sequence
  node-groups/
    <id>/
      group.json            one shared node group
      cels/<id>.json        cels for any drawings inside it
  assets/                   images, audio and other imported files
  scenes/
    <id>/
      scene.json            graph, timeline and settings
      cels/
        <id>.json           one cel: strokes, boundary lines and fills
      pinned/               frozen copies of shared items, if any
```

- Everything is UTF-8 JSON except imported assets.
- File names are IDs, so renaming something never moves a file. Names are stored inside the files.
- Paths are relative, use `/`, and are lowercase, so they behave the same on every system.
- Previews, compiled shaders and other caches live outside the project and can always be rebuilt.
- For sharing, a project can be packed into **one zip file** with the same contents.

### Why JSON for artwork

A synthetic drawing with 300 strokes and 3,600 points, each with position, handles and width:

| Format | Size |
|---|---|
| JSON | 188 KB |
| JSON, zipped | 75 KB |
| Binary, zipped | 86 KB |

One file per cel means a scene can load only the cels it needs and save only those that changed.

## 3. Projects and scenes

| Project | Scene |
|---|---|
| Color models | Nodes and wires |
| Shared node groups, including their drawings and cels | Groups, layers and blocks |
| Imported assets | Drawings and cels |
| Default resolution, frame rate and color settings | Overrides of those defaults |
| Scene order | Length in frames |

- A scene can refer to its project. A project never refers into a scene, and scenes never refer to each other.
- Because each scene is its own folder, two people can work on different scenes without touching the same files.
- **Export scene** makes a small standalone project containing the scene and only the shared items it uses.

### Shared items

- **Colors:** strokes, fills and nodes save a color picker and its values, such as a place on a picture or the ID of "Hero / skin". Changing the color model updates every scene. See below.
- **Presets:** node groups to start from. They are copied when used, not linked. `folder` is the heading that one is under, if it has one. The one with the ID `preset-drawing` replaces the usual drawing.
- **Node groups:** a scene places a *linked* instance and may override its exposed parameters. Changing the shared group updates every scene that uses it.
- **Drawings:** scenes share a drawing, such as a walk cycle, by putting it in a shared node group. Editing its cels from any scene changes them everywhere, so the app must make that clear before the edit.
- **Pinning:** a scene can pin a shared item so later changes don't affect it. Pinning stores a frozen copy in the scene's `pinned/` folder and remembers the original, so it can be unpinned later. A finished scene can pin everything it uses at once, including color models.
- **Make local** copies a shared item into the scene and breaks the link for good, so it can be edited there.
- If a shared item is missing, the scene still opens, shows a warning and keeps the reference.

## 4. Records

Inside a scene, everything is a flat table of records. Records refer to each other by ID and are never nested.

| Record | Holds |
|---|---|
| Node | Its name, if someone gave it one, type and version, parameters, keyframes, `own`, `tagged` and `tagColor` (see below), and `alwaysActive`. Without that, only nodes that aren't on the timeline are active on every frame |
| Wire | From and to, which are nodes or groups and never layers, output and input name, and whether it is automatic. Without an output name it carries the image. Order comes from the timeline rows, unless the composite has its own |
| Group | Child rows, depth (z), exposed sockets and parameters, looping, `tagged` and `tagColor` |
| Layer | Its blocks, depth (z), the preset for its new drawings, if it isn't the usual one, or `node`, if each drawing is a single node of that type without a group, `onionSkin: false` if it is left out of the onion skin, and its sounds |
| Block | Node or node group placed, start, content length, visible length, looping, cel list |
| Drawing | Its cels. Used by the Brush node, whose type is still called `core.stroke`, and the other parts, such as fills and pegs |
| Cel | Name and file |

One cel file holds the strokes, boundary lines, fills and pegs together, so stroke and fill names cannot differ.

### Example: part of `scene.json`

```json
{
  "format": "studio.scene",
  "version": 8,
  "id": "sc-7k2m",
  "name": "Hero walks in",
  "settings": { "length": 48 },
  "nodes": {
    "n-stroke1": { "type": "core.stroke", "typeVersion": 1, "drawing": "d-legs1", "params": {} },
    "n-fill1":   { "type": "core.fill",   "typeVersion": 1, "drawing": "d-legs1", "params": {} },
    "n-mix1":    { "type": "core.composite", "typeVersion": 1, "params": { "flatten": true } },
    "n-mix2":    { "type": "core.composite", "typeVersion": 1, "params": {} },
    "n-mix3":    { "type": "core.composite", "typeVersion": 1, "params": {} }
  },
  "wires": {
    "w-1": { "from": "n-stroke1", "to": "n-mix1", "socket": "image", "automatic": true },
    "w-2": { "from": "n-fill1", "to": "n-mix1", "socket": "image", "automatic": true },
    "w-3": { "from": "n-mix1", "to": "g-legs1", "socket": "image", "automatic": true },
    "w-4": { "from": "g-legs1", "to": "n-mix2", "socket": "image", "automatic": true },
    "w-5": { "from": "n-mix2", "to": "g-char", "socket": "image", "automatic": true },
    "w-6": { "from": "g-char", "to": "n-mix3", "socket": "image", "automatic": true },
    "w-7": { "from": "n-mix3", "to": "root", "socket": "image", "automatic": true }
  },
  "groups": {
    "root":    { "name": "Hero walks in", "rows": ["g-char"], "nodes": ["n-mix3"] },
    "g-char":  { "name": "Character", "rows": ["l-legs"], "nodes": ["n-mix2"] },
    "g-legs1": { "name": "legs-1", "nodes": ["n-stroke1", "n-fill1", "n-mix1"] }
  },
  "layers": {
    "l-legs": { "name": "legs", "blocks": ["b-1"] }
  },
  "blocks": {
    "b-1": {
      "places": "g-legs1",
      "start": 0, "contentLength": 8, "visibleLength": 24, "loop": true,
      "cels": [[0, "c-1"], [2, "c-2"], [4, "c-3"], [6, "c-4"]]
    }
  },
  "drawings": {
    "d-legs1": { "cels": ["c-1", "c-2", "c-3", "c-4"] }
  },
  "cels": {
    "c-1": { "name": "legs-1-1" },
    "c-2": { "name": "legs-1-2" },
    "c-3": { "name": "legs-1-3" },
    "c-4": { "name": "legs-1-4" }
  }
}
```

Animated settings are saved in the node under `keyframes`, as `[frame, value]` or `[frame, value, type]`, where the type is `sharp` or `hold`, and smooth if there is none. Two types have more to say: `{ "curve": [x, y, x, y] }` has the ways to the handles before and after the keyframe, in frames and in value, with `"corner": true` if they don't have to be in line, and `{ "expression": "value + wave(24, 10)" }` has a formula. The value is a number, or a list of numbers that move together. Frames count from the start of the block. An effect can also save other data in `params`, such as the points of a drawn curve:

```json
"n-bend1": {
  "type": "core.curve", "typeVersion": 1,
  "params": { "curve": [400, 500, 133, 0, 800, 500, 133, 0] },
  "keyframes": { "y1": [[0, 0], [12, -80]] }
}
```

A group shows whatever is wired to its own ID, normally a composite node inside it. Version 2 of the format added these nodes, and version 3 gave every input one wire, except a composite's. Version 4 added pegs, color pickers, presets and wires for values. Version 5 added lists in keyframes, and called the type `linear` `sharp`. In version 6, wires go between nodes instead of layers: each wire of a layer went to everything on it, and a drawing on two layers became two that share their cels. Version 7 added keyframes with handles or a formula, and composites with an order of their own: `order` in their `params` is a list of the nodes and groups that are connected, the front one first. Since version 9, the `nodes` of a group can also be groups. Those are only in the graph, and have no row on the timeline. A group that a block places can also have layers in its `rows`, whose blocks count from the start of that one, and layers no longer have `parts` and `without`. In version 11, a sketch is a Brush with the setting `sketch`, and no longer a node of the type `core.sketch`. In version 12, Hold nodes took the place of `rates` in the settings of a scene, which held all of it. Version 10 was never used. Older scenes are changed to match when they are opened.

**Art of its own.** The nodes of a drawing share the art in its cels. A node with `own` uses other art instead, which each cel has under that name in `more`: `"own": "stroke2"` goes with `"more": {"stroke2": {"strokes": [...]}}`. So a drawing can have several nodes of a type. A node with `own` but without a `drawing` is only in the graph. It uses the cels of the drawing that it gets its `timing` from.

**Tags.** `"tagged": true` on a node or a group keeps it on the timeline while the group around it is closed there. The first tagged node in a drawing stands for it, and is what selecting the drawing selects. `tagColor` is the color of the tag: `orange`, `lemon`, `lime`, `mint`, `blueberry`, `grape` or `vanilla`. Without it, or with one that a version doesn't know, the tag is strawberry. Versions from before the colors keep the field and show a plain tag.

**Timing.** A wire to the input `timing` of a node with a drawing hands the choice of cels to another node. That one saves `timing` in its `params`: a list of `[frame, name]` in frame order, counted from the start of the scene, where each name is that of a cel and stays until the next. The block's own list of cels is kept, but not used. A name without a cel shows nothing, and drawing there makes the cel. The Brush node has an output `timing`, which goes to the same input of the drawing's other parts. It only passes on which cel shows, so it never counts as what decides that. Nodes outside of a drawing can get the same from its group, by a wire from the output `timing` of the group. Each drawing on the layer has such a wire. A node of the type `core.timingMarks` has moments without drawings. They are the keyframes of its setting `marks`, whose values mean nothing. Before, the wires with the timing carried `strokes`. They are changed when a scene or a preset is opened. A wire to the input `matte` carries a second picture, which only that node uses.

Every scene has a group called `root` that holds its top-level rows. Notes are saved in the scene as `notes`, each with its `frame`, its `text`, and `done` if it is. Frames that the onion skin always shows are saved as `onionMarkers`, each with its `frame`, and an `opacity` from 0 to 1 if it was set. Frames count from 0 in files. The UI can show them from 1.

Nodes and groups can have a `position`, `[x, y]`, which is where they are in the graph view. A group can also have an `outputPosition` for its output. Without them, the graph is arranged automatically.

### Example: a cel

```json
{
  "format": "studio.cel",
  "version": 1,
  "id": "c-1",
  "strokes": [
    { "id": "s-1", "color": { "model": "cm-hero", "color": "line" },
      "points": [[100.0, 200.0, 0.0, 0.0, 12.5, 4.0, 3.2], [140.0, 210.0, -12.5, -4.0, 0.0, 0.0, 2.1]] }
  ],
  "lines": [],
  "fills": [],
  "pegs": [{ "name": "hand", "at": [140.0, 210.0] }]
}
```

Each stroke point is `x, y, handle in x, y, handle out x, y, width`. Handles are relative to the point.

A stroke can also have a `brush`, such as `{ "tip": "Leaf", "scatter": 40, "full": 26, "least": 0.5, "seed": 9120 }`. It has the settings of the brush that aren't the default, under the names that `ink.rs` in the compiler lists, and four more: `full` is the width at full pressure, `least` how wide the lightest touch is as a part of that, `seed` decides everything random, and `start` tells how far along the brush the stroke begins, if something was cut off before. Without a `brush`, it is a plain round line. A version that doesn't know the field keeps it, and draws the plain line.

A sound on a layer has a `file` in the project folder, such as `sounds/steps.wav`, and in frames its `start`, its `length`, and `from`, which is how much of the file is skipped. `volume` is 1 for no change.

**Pegs.** A setting for a peg saves `{"layer": ..., "peg": ...}`. In each drawing, a wire goes from the output `pegs` of its Drawing Pegs node to the input `pegs` of its composite. For each drawing on the layer, another goes from the same output of that composite to the setting. A node inside the same drawing, or of a drawing without a composite, gets it from the Drawing Pegs node itself. The commands add and remove the wires to settings, so that both always say the same. The wire to the composite is the user's: without it, only nodes inside of the drawing get its pegs. Before format 8 it didn't exist, and opening a scene adds it. A name that is empty stands for the first peg. If a wire brings a picture to such a setting instead, from an output `image`, the peg is seen in that picture, and there is no wire for the pegs themselves. Without a saved peg it is the first one in it.

A Brush saves the `color` and the `brush` that its tools start with. A brush that comes with the program is only its name, `{"name": "Sketch pencil"}`, and one of the user's own has its `values` as well. With `sketch`, its strokes only show while editing. Before version 11, those of a sketch were in the list `sketches` of a cel. They are read as the art `sketch` in `more`.

In a stroke with `pencil`, that is the width everywhere, and the last number of each point is an opacity from 0 to 1 instead.

Some keyframes are markers, such as `[[0, 2, "hold"], [24, 3, "hold"]]` for the setting `frames` of a Hold: from frame 0 each picture stays for 2 frames, and from frame 24 for 3. They always have the type `hold`. What the setting has in `params`, or else its default, counts before the first one.

### Pictures and videos

A cel can have a `picture`, such as `"media/tree.png"`, which the Bitmap node of its drawing shows.

Bitmap Sequence and Video nodes save their files in `params`, under `media`:

```json
{ "folder": "media/run", "files": ["run_01.png", "run_02.png"] }
{ "file": "media/clip.mp4", "frames": 45, "rate": [30, 1], "size": [640, 360] }
```

- A sequence lists every file, so one that is gone doesn't move the others to other frames.
- What is known about a video is saved as well, so its timing stays the same without the file.
- A block can have a `from`, which is how many frames of the files it skips. It is negative if they start later. Copies of a block have their own.
- **Files outside the project** have a whole path instead, such as `C:/art/tree.png` or `/art/tree.png`. The same goes for sounds. Paths inside the project never start with a slash or a drive.
- A file that is missing never stops a scene from opening. `taffy-cli check` lists all of them.

### Colors

```json
{ "picker": "core.wheel", "version": 1, "params": { "hue": 20.0, "saturation": 0.6, "lightness": 0.8, "alpha": 1.0 } }
{ "picker": "core.model", "version": 1, "params": { "image": "model-hero-day", "x": 30.0, "y": 37.0 } }
{ "picker": "core.named", "version": 1, "params": { "model": "cm-hero", "color": "line" } }
```

Places on a picture count in pixels from the top left. The two forms from before there were pickers, `model` with `color` and `space` with `rgba`, still work.

The file of a color model with named colors, which the program calls a color group:

```json
{ "format": "studio.colorModel", "version": 8, "id": "cm-hero", "name": "Hero",
  "colors": { "k-line": { "name": "Line", "space": "linear-srgb", "rgba": [0.02, 0.01, 0.03, 1.0] } },
  "order": ["k-line"], "place": 1 }
```

`order` is how the colors are listed, and `place` is where the group is among the others. Both can be left out. A color keeps its ID when it moves to another group. If it isn't in the `model` that is saved with a shape, the other groups are searched for it.

A node that uses a peg saves `{ "layer": "l-arm", "peg": "hand" }`.

## 5. Rules for the format

- **IDs** are permanent and unique within a project. They use only lowercase letters, digits and `-`, because they are also file names. Real IDs are random, so items from two projects can be combined without clashes; the examples use short ones for readability.
- **Frame rates** are fractions, such as `24000/1001`, to avoid audio drift.
- **Color values** are linear floats that can exceed 1.0, stored with the name of their color space. Color is not multiplied by alpha.
- **Stable output:** keys are written in a fixed order, so saving an unchanged file produces the same file. This keeps version control useful.
- **Versions:** every file has a format version. Older files are upgraded when opened. Files from a newer version are refused for now, and could later open read-only.
- **Unknown data is kept.** Unrecognized fields, and nodes from missing plugins, are written back unchanged.

## 6. Editing and undo

All changes are **transactions**: named lists of small edits that add, change or remove records.

```
Transaction "Draw stroke"
    change  cel c-3: add stroke s-91
```

- The program works out the reverse of each edit, so every tool and plugin gets undo automatically.
- A transaction is checked before it is applied. One that leaves a broken reference is rejected as a whole.
- A drag becomes one undo step, not hundreds.
- The document is an unchanging snapshot that each transaction replaces, sharing unchanged data. Rendering and saving can use a consistent version while the animator keeps drawing.
- There is one undo history per window, covering scene and project edits in the order they were made.

### Deleting shared things

Blocks can share nodes and cels, so deleting a block removes only the block. Nodes and cels with no remaining users are kept and listed as unused. An explicit "Remove unused" command clears them, and can be undone until the project is closed.

## 7. Saving

- Only changed files are written. Each is written to a temporary file and then renamed, so an interrupted save can't leave half a file.
- New cel files are written before the `scene.json` that refers to them.
- A recovery log outside the project records each transaction between saves, so a crash loses almost nothing.
- If another program changes a file while the project is open, the app offers to reload it and never silently overwrites it.

## 8. Interfaces

| For | Interface |
|---|---|
| Rust code and the app itself | A `studio-model` library with no UI or GPU code |
| Plugins | The same records and transactions, through the plugin API |
| Other languages | The JSON files and their published schemas |
| Pipelines and scripts | A command-line tool to inspect, validate, pack and later render |

External tools can edit files directly when the project is closed. The validator checks references and formats.
