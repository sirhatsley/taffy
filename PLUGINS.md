# Plugins

Status: first version, 2026-12-31. A plugin adds nodes. They are described by a file and drawn by a shader, and need no program code. Companion to `COMPILER.md`, which explains shaders in more detail.

## Using plugins

**File > Plugins...**, or the button on the start screen.

- **Import plugin...** takes a `.taffyplugin` or `.zip` file. Dropping one on the window, or opening one with Taffy, does the same. Taffy checks all of it first, then shows what it is and what it replaces, and asks.
- **The checkbox** turns a plugin on or off. This works while a project is open.
- **Remove** deletes it. Scenes keep its nodes with their settings and wires, and show them again once it is back.
- **A scene with nodes from a missing plugin** says so at the top of the window, with the name of the plugin.
- **If a plugin stops the graphics card,** start Taffy without a project and turn it off there.

Plugins are installed for the user, not in the project. They are in `Taffy/plugins`, in `%APPDATA%` on Windows, `~/Library/Application Support` on macOS and `~/.local/share` on Linux. `taffy-cli` uses the same ones.

## Making one

Copy [examples/plugins/taffy-examples](examples/plugins/taffy-examples), give it an ID of its own, and choose **Use a folder...** in the window. Taffy then uses the files where they are, and loads them again whenever you save. With a mistake, the last version that worked stays, and the window says what is wrong.

```
taffy-cli plugin check my-plugin
taffy-cli plugin pack my-plugin my-plugin.taffyplugin
```

A packed plugin is a zip file with `plugin.json` at the top or in one folder. So a download from GitHub can be imported as it is. Only the shaders that `plugin.json` names are installed, and a README, LICENSE and CHANGELOG.

### plugin.json

```json
{
  "format": "taffy.plugin",
  "api": 1,
  "id": "acme-lights",
  "name": "Acme Lights",
  "version": "1.0.0",
  "nodes": [
    {
      "id": "flicker",
      "version": 1,
      "label": "Flicker",
      "role": "perLayer",
      "inPlace": true,
      "reach": 0,
      "shader": "flicker.wgsl",
      "settings": [
        { "name": "strength", "label": "Strength", "type": "slider", "default": 0.3, "min": 0, "max": 1 }
      ]
    }
  ]
}
```

| Plugin | |
|---|---|
| `api` | What the plugin was made for. This is version 1. Older versions of Taffy refuse a plugin with a higher number |
| `id` | Permanent. Lowercase letters, digits and `-`. Scenes save nodes as `acme-lights.flicker` |
| `version` | Three numbers |
| `about`, `author`, `license`, `website` | Can be left out |

| Node | |
|---|---|
| `id` | Permanent. Letters and digits |
| `version` | See "Changing a node". 1 if left out |
| `label`, `about`, `group` | What the user sees. `group` is the heading in the lists, by default the name of the plugin. Use one that is there, such as "Filter", if it fits |
| `role` | `source` makes a picture. `perLayer` changes each layer by itself, and keeps depth. `flatten` gets everything as one layer. Use `perLayer` only if changing layers one by one gives the same result as changing them together |
| `inPlace` | `true` if every point stays where it is, as with a change of color. Drawing tools then work through the node. Otherwise they are blocked behind it, because they can't know where things went |
| `reach` | How far it draws outside of its input, so that the rest can be skipped. A number, the name of a setting, or `{ "setting": "radius", "times": 2, "plus": 1 }`. If left out, the node is drawn everywhere, which is right but slower. **Too small a number cuts the picture off** |
| `matte` | The name of a second picture. The shader reads it with `matte_image(p, ctx)`, and `params.connected` is 1 if there is one |

### Settings

Each has a `name`, a `label`, a `type`, and maybe a `hint`. The shader reads it as `params.<name>`. Sliders, sizes and numbers can have keyframes, and numbers and colors can be connected to other nodes.

| `type` | Needs | In the shader |
|---|---|---|
| `slider` | `default`, `min`, `max` | `f32` |
| `size` | the same, with more room for small values | `f32` |
| `count` | the same. It has no keyframes | `f32` |
| `number` | `default`, maybe `speed` | `f32` |
| `switch` | `default` | `f32`, 0 or 1 |
| `choice` | `options`. The first is the default | `f32`, the place in the list from 0 |
| `color` | `default`: red, green, blue and alpha, in linear light | `vec4f`, not multiplied by alpha |
| `place` | maybe `default`, as parts of the page: `[0.5, 0.5]` | `vec2f`. The user gets two numbers and a handle in the picture |

### The shader

WGSL with one function, `fn sample(p: vec2f, ctx: Ctx) -> vec4f`. It gives the color at a point of the scene, in linear light and multiplied by its opacity. `input_image(p, ctx)` reads the input at any point, as often as needed, though every time costs. `ctx.time` is the frame. `COMPILER.md`, section 6, lists the other functions. Helper functions, `const` and `struct` can have any name.

A loop without an end can't be found beforehand, and stops the graphics card.

### Changing a node

Scenes save which version of a node they use, and never change to another by themselves. Changes that make old scenes look different need a **new version**. There are two ways:

- **Keep both.** Leave the old entry, and add another with the same `id` and a higher `version`. Lists only offer the newest. This is the only way if the new one can't look the same.
- **Replace it,** and say how nodes of the old version become the new one:

```json
"version": 2,
"upgrades": [
  { "from": 1, "steps": [
    { "default": "size", "value": 0.5 },
    { "scale": "size", "by": 100 },
    { "rename": "size", "to": "width" }
  ] }
]
```

| Step | |
|---|---|
| `"rename"`, `"to"` | A setting has another name. Keyframes and wires go along. A place is two settings, such as `middleX` and `middleY` |
| `"scale"`, `"by"`, `"plus"` | A number means something else. It is multiplied, then added to. Numbers from other nodes stay as they are |
| `"default"`, `"value"` | What the setting was if nobody changed it. Use it when the default is another one now, and before scaling |
| `"remove"` | A setting is gone |

Steps happen in order. Each older version needs its own entry in `upgrades`. Nodes are updated when a scene is opened, or at once in an open project, where it can be undone.

Before an update that leaves out a version and doesn't say how to replace it, Taffy warns the user.

New settings, texts and faster shaders don't need one.

## How it works

`studio-plugins` reads, checks and installs. Its nodes use `studio-api`, like the built-in ones.

- **Names:** every node is called `<plugin>.<name>`, and `Registry::add_plugin` refuses anything else. Plugins can't collide or pose as built-in nodes, and a missing node says which plugin it is from.
- **Checks:** all nodes of a scene share one shader, so a bad one would leave the picture empty. Each node's shader is therefore built alone and validated with `naga`, which `wgpu` uses too. That happens on import, on every start and after every change, so the graphics driver never gets a shader that isn't valid.
- **Installing:** the new version is written completely, then takes the place of the old one. If that is interrupted, the old one is still there the next time.
- **Swapping:** `Compiler::set_registry` changes the node types while a project is open. Undo, drawings and shapes aren't touched. The window waits for the end of a stroke.
- **The same everywhere:** the window, exports and `taffy-cli` all use `Plugins::registry`.

## Not possible yet

- Program code: tools, gestures, calculated values, and a way back through a node that moves things. It is planned as sandboxed WebAssembly
- Color pickers, brushes, presets, importers and exporters, commands and panels
- More than two pictures in a node, pictures that come with the plugin, and the input on another frame
- Signed plugins, a list to browse, and updates
- Saving in the project which plugins it needs, with their versions and websites
