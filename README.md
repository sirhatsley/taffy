<p align="center">
  <img src="crates/studio-app/assets/logo-pink.png" alt="Taffy" width="420">
</p>

<p align="center">Hand-drawn animation with some stretch.</p>

Taffy is a free, open-source 2D animation program for people who like to play. Draw frame by frame, then bend, push and tween your drawings between the frames. Everything is made of vector shapes and connected nodes.

![The Taffy window with a running girl in a striped scarf, her node graph and her timeline](docs/screenshot.png)

> **Taffy is at an early stage.** Expect bugs and changes, and keep copies of your work. It has mostly been tried on Windows.

## What it does

- **Drawing** with pen pressure, a stabilizer, onion skin, sketch layers, and fills that close small gaps
- **A library of vector brushes:** inks, pencils, charcoal, paint, calligraphy, sprays and stamps that stay sharp at any size, with settings to make your own
- **Changing strokes** that are there: push, smooth or thicken them, give them another brush, or erase up to a crossing
- **Bending drawings** with curves, a mesh, or brushes that push the picture around
- **A timeline** with keyframes, looping blocks, and drawing on twos or threes, and an X-sheet
- **A function editor** with curves and formulas
- **A node graph** for effects, colors, pegs and constraints
- **Named colors** in groups, so that changing one changes every drawing that uses it
- **Your own workspace**, with panels that dock, share tabs or float
- **Pictures and videos** beside your drawings, one by one, as sequences or as files that ffmpeg can read
- **Sound**, with lip-sync through [Rhubarb](https://github.com/DanielSWolf/rhubarb-lip-sync) (a separate download)
- **Plugins** that add nodes, from a file or from your own folder
- **Rendering** to MP4 (needs [ffmpeg](https://ffmpeg.org), as videos do), AVI or PNG pictures

![Eight brushes on a drawing, and the library they come from. All of them are vectors](docs/brushes.png)

![Bending the scarf with a curve. It is one drawing, moved by four keyframes that repeat](docs/bending.png)

## Trying it

If the [releases page](https://github.com/sirhatsley/taffy/releases) has a download for your system, unpack it and open Taffy. The programs aren't signed, so Windows and macOS warn about them the first time.

To build it yourself, install Rust 1.95 or newer from [rustup.rs](https://rustup.rs). On Linux, also install the ALSA development files (`libasound2-dev` on Debian and Ubuntu). Then:

```
git clone https://github.com/sirhatsley/taffy.git
cd taffy
cargo run --release -p studio-app
```

To start with the sample project from the pictures:

```
cargo run -p studio-cli -- demo my-demo
cargo run --release -p studio-app -- my-demo
```

## How it works

| File | About |
|---|---|
| [DESIGN.md](DESIGN.md) | Goals and decisions |
| [PLAN.md](PLAN.md) | What is built, how to use it, and what is missing |
| [NODES.md](NODES.md) | The nodes, and ideas for more |
| [PLUGINS.md](PLUGINS.md) | Installing plugins, and making them |
| [COMPILER.md](COMPILER.md) | How nodes become shaders, and how to write a node |
| [TUTORIAL.md](TUTORIAL.md) | How to change the tutorial |
| [TIMELINE.md](TIMELINE.md) | How the timeline works |
| [DATA_MODEL.md](DATA_MODEL.md) | The project files |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Branches, checks and releases |

## License

Taffy is under the [GNU General Public License, version 3](LICENSE). The interface uses the font [Inter](https://rsms.me/inter/), under the [SIL Open Font License](crates/studio-app/fonts/Inter-LICENSE.txt).
